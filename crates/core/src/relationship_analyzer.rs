use crate::domain::{
    JoinCardinality, JoinType, Relationship, RelationshipId, RelationshipSuggestion,
    SchemaEmbedding, TableProfile,
};
use crate::ports::LlmClient;
use crate::ports::{LlmStreamEvent, LlmSummarizeRequest};
use crate::schema_retrieval::{cosine_similarity, render_catalog_text};

#[derive(Debug, Clone)]
pub struct RelationshipAnalysis {
    pub left_table: String,
    pub left_column: String,
    pub right_table: String,
    pub right_column: String,
    pub join_type: JoinType,
    pub cardinality: JoinCardinality,
    pub confidence: f32,
    pub evidence: Vec<String>,
    pub needs_user_input: bool,
}

#[derive(Debug, Clone)]
pub struct RelationshipAnalysisReport {
    pub suggestions: Vec<RelationshipAnalysis>,
}

pub type ValueOverlapFn = dyn Fn(&str, &str, &str, &str) -> Option<f64>;

/// Embedding similarity threshold for pre-filtering table pairs.
const EMBEDDING_SIMILARITY_THRESHOLD: f32 = 0.3;

pub fn analyze_relationships(
    catalog: &[TableProfile],
    confirmed: &[Relationship],
    llm: Option<&dyn LlmClient>,
    check_overlap: Option<&ValueOverlapFn>,
    embeddings: Option<&[SchemaEmbedding]>,
) -> RelationshipAnalysisReport {
    let mut suggestions = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // Pre-compute table-level embedding vectors for fast similarity check
    let table_vectors: Option<std::collections::HashMap<String, Vec<f32>>> =
        embeddings.map(|embs| {
            embs.iter()
                .filter(|e| matches!(e.embedding_type, crate::domain::SchemaEmbeddingType::Table))
                .filter_map(|e| {
                    let table_name = extract_table_name_from_embedding(&e.embedding_text)?;
                    Some((table_name, e.vector.clone()))
                })
                .collect()
        });

    let catalog_text = render_catalog_text(catalog, confirmed);

    for (li, left) in catalog.iter().enumerate() {
        for right in catalog.iter().skip(li + 1) {
            if left.table_name.eq_ignore_ascii_case(&right.table_name) {
                continue;
            }

            // Pre-filter: skip pairs with low embedding similarity
            if let Some(ref vectors) = table_vectors {
                if let (Some(lv), Some(rv)) = (
                    vectors.get(&left.table_name),
                    vectors.get(&right.table_name),
                ) {
                    if cosine_similarity(lv, rv) < EMBEDDING_SIMILARITY_THRESHOLD {
                        continue;
                    }
                }
            }

            // Check if already confirmed
            let already_confirmed = confirmed.iter().any(|r| {
                (r.left_table == left.table_name && r.right_table == right.table_name)
                    || (r.left_table == right.table_name && r.right_table == left.table_name)
            });
            if already_confirmed {
                continue;
            }

            let mut found = None;
            if let Some(analysis) = detect_relationship(left, right, check_overlap) {
                found = Some(analysis);
            } else if let Some(analysis) = detect_relationship(right, left, check_overlap) {
                found = Some(analysis);
            }

            if let Some(mut analysis) = found {
                // LLM adjudication for uncertain relationships
                if analysis.needs_user_input && llm.is_some() {
                    if let Some(improved) =
                        adjudicate_relationship(llm.unwrap(), &analysis, left, right, &catalog_text)
                    {
                        analysis = improved;
                    }
                }

                let sig = format!(
                    "{}:{}:{}:{}",
                    analysis.left_table,
                    analysis.left_column,
                    analysis.right_table,
                    analysis.right_column
                );
                if seen.insert(sig) {
                    suggestions.push(analysis);
                }
            }
        }
    }

    RelationshipAnalysisReport { suggestions }
}

fn detect_relationship(
    left: &TableProfile,
    right: &TableProfile,
    check_overlap: Option<&ValueOverlapFn>,
) -> Option<RelationshipAnalysis> {
    let right_id = right
        .fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("id"));

    if let Some(right_id) = right_id {
        for left_col in &left.fields {
            if !looks_like_fk(&left_col.name) {
                continue;
            }

            let key = normalize_name(strip_fk_suffix(&left_col.name));
            let right_name = normalize_name(&right.table_name);
            let right_singular = singularize(&right_name);

            if key != right_name && key != right_singular {
                continue;
            }

            let mut evidence = vec![format!(
                "FK pattern: {}.{} → {}.{}",
                left.table_name, left_col.name, right.table_name, right_id.name
            )];
            let mut confidence = 0.65f32;

            if let Some(overlap_fn) = check_overlap {
                if let Some(overlap) = overlap_fn(
                    &left.table_name,
                    &left_col.name,
                    &right.table_name,
                    &right_id.name,
                ) {
                    if overlap > 0.8 {
                        evidence.push(format!("value overlap: {:.0}%", overlap * 100.0));
                        confidence = 0.92;
                    } else if overlap > 0.3 {
                        evidence.push(format!("moderate overlap: {:.0}%", overlap * 100.0));
                        confidence = 0.6;
                    } else {
                        continue;
                    }
                }
            }

            return Some(RelationshipAnalysis {
                left_table: left.table_name.clone(),
                left_column: left_col.name.clone(),
                right_table: right.table_name.clone(),
                right_column: right_id.name.clone(),
                join_type: JoinType::Left,
                cardinality: JoinCardinality::ManyToOne,
                confidence,
                evidence,
                needs_user_input: confidence < 0.7,
            });
        }
    }

    // Same-name column detection
    for left_col in &left.fields {
        for right_col in &right.fields {
            if left_col.name.eq_ignore_ascii_case(&right_col.name)
                && !left_col.name.eq_ignore_ascii_case("id")
                && compatible_types(&left_col.data_type, &right_col.data_type)
            {
                let mut evidence = vec![format!(
                    "same column name: {} in both tables",
                    left_col.name
                )];
                let mut confidence = 0.55f32;

                if let Some(overlap_fn) = check_overlap {
                    if let Some(overlap) = overlap_fn(
                        &left.table_name,
                        &left_col.name,
                        &right.table_name,
                        &right_col.name,
                    ) {
                        if overlap > 0.5 {
                            evidence.push(format!("value overlap: {:.0}%", overlap * 100.0));
                            confidence = 0.78;
                        }
                    }
                }

                return Some(RelationshipAnalysis {
                    left_table: left.table_name.clone(),
                    left_column: left_col.name.clone(),
                    right_table: right.table_name.clone(),
                    right_column: right_col.name.clone(),
                    join_type: JoinType::Inner,
                    cardinality: JoinCardinality::ManyToMany,
                    confidence,
                    evidence,
                    needs_user_input: confidence < 0.7,
                });
            }
        }
    }

    None
}

fn adjudicate_relationship(
    llm: &dyn LlmClient,
    analysis: &RelationshipAnalysis,
    left: &TableProfile,
    right: &TableProfile,
    catalog_context: &str,
) -> Option<RelationshipAnalysis> {
    let prompt = format!(
        "你是数据库关系分析器。判断以下两个表之间的关联是否真实。\n\n\
         表 A: {} (列: {})\n\
         表 B: {} (列: {})\n\
         候选关系: {}.{} → {}.{}\n\
         证据: {}\n\
         置信度: {:.2}\n\n\
         全局 Schema 上下文:\n{}\n\n\
         输出 JSON: {{\"is_valid\":true/false,\"join_type\":\"LEFT/INNER\",\
         \"cardinality\":\"MANY_TO_ONE/ONE_TO_MANY/MANY_TO_MANY/ONE_TO_ONE\",\
         \"confidence\":0.XX,\"reason\":\"一句话理由\"}}",
        left.table_name,
        left.fields
            .iter()
            .map(|f| format!("{}:{}", f.name, f.data_type))
            .collect::<Vec<_>>()
            .join(", "),
        right.table_name,
        right
            .fields
            .iter()
            .map(|f| format!("{}:{}", f.name, f.data_type))
            .collect::<Vec<_>>()
            .join(", "),
        analysis.left_table,
        analysis.left_column,
        analysis.right_table,
        analysis.right_column,
        analysis.evidence.join("; "),
        analysis.confidence,
        catalog_context,
    );

    let mut sink = |_event: LlmStreamEvent| {};
    let request = LlmSummarizeRequest {
        question: prompt,
        context: String::new(),
    };

    match llm.summarize(request, &mut sink) {
        Ok(response) => parse_llm_relationship_response(&response.conclusion_json, analysis),
        Err(_) => None,
    }
}

fn parse_llm_relationship_response(
    raw: &str,
    original: &RelationshipAnalysis,
) -> Option<RelationshipAnalysis> {
    let json_str = raw
        .find('{')
        .and_then(|s| raw.rfind('}').map(|e| &raw[s..=e]))?;
    let value: serde_json::Value = serde_json::from_str(json_str).ok()?;

    let is_valid = value.get("is_valid")?.as_bool()?;
    if !is_valid {
        return None; // LLM rejects this relationship
    }

    let join_type = match value.get("join_type")?.as_str()? {
        "INNER" => JoinType::Inner,
        _ => JoinType::Left,
    };
    let cardinality = match value.get("cardinality")?.as_str()? {
        "ONE_TO_ONE" => JoinCardinality::OneToOne,
        "ONE_TO_MANY" => JoinCardinality::OneToMany,
        "MANY_TO_ONE" => JoinCardinality::ManyToOne,
        _ => JoinCardinality::ManyToMany,
    };
    let confidence = value.get("confidence")?.as_f64()? as f32;
    let reason = value
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("LLM classified");

    let mut evidence = original.evidence.clone();
    evidence.push(format!("LLM: {reason}"));

    Some(RelationshipAnalysis {
        left_table: original.left_table.clone(),
        left_column: original.left_column.clone(),
        right_table: original.right_table.clone(),
        right_column: original.right_column.clone(),
        join_type,
        cardinality,
        confidence: confidence.max(original.confidence),
        evidence,
        needs_user_input: confidence < 0.7,
    })
}

pub fn build_relationship_suggestions_from_analyses(
    analyses: &[RelationshipAnalysis],
) -> Vec<RelationshipSuggestion> {
    analyses
        .iter()
        .map(|a| RelationshipSuggestion {
            relationship: Relationship {
                id: RelationshipId::new(),
                name: format!(
                    "{}.{} ↔ {}.{}",
                    a.left_table, a.left_column, a.right_table, a.right_column
                ),
                left_table: a.left_table.clone(),
                left_column: a.left_column.clone(),
                right_table: a.right_table.clone(),
                right_column: a.right_column.clone(),
                join_type: a.join_type,
                cardinality: a.cardinality,
                confirmed_by_user: false,
            },
            reason: a.evidence.join("; "),
        })
        .collect()
}

fn extract_table_name_from_embedding(text: &str) -> Option<String> {
    // format: "table: users\n..." or "Table: users\n..."
    text.lines().next().and_then(|line| {
        line.strip_prefix("table: ")
            .or_else(|| line.strip_prefix("Table: "))
            .map(|s| s.trim().to_owned())
    })
}

fn looks_like_fk(column: &str) -> bool {
    column.ends_with("_id") || column.contains("_id_")
}

fn strip_fk_suffix(column: &str) -> &str {
    column.strip_suffix("_id").unwrap_or(column)
}

fn normalize_name(value: &str) -> String {
    value.to_ascii_lowercase()
}

fn singularize(value: &str) -> String {
    value
        .strip_suffix('s')
        .unwrap_or(value)
        .to_ascii_lowercase()
}

fn compatible_types(a: &str, b: &str) -> bool {
    let a = a.to_ascii_uppercase();
    let b = b.to_ascii_uppercase();
    if a == b {
        return true;
    }
    let ints = ["INTEGER", "INT", "BIGINT", "SMALLINT", "TINYINT"];
    let floats = ["DOUBLE", "FLOAT", "REAL", "DECIMAL", "NUMERIC"];
    let texts = ["VARCHAR", "TEXT", "STRING"];
    ints.contains(&a.as_str()) && ints.contains(&b.as_str())
        || floats.contains(&a.as_str()) && floats.contains(&b.as_str())
        || texts.contains(&a.as_str()) && texts.contains(&b.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::FieldProfile;

    fn make_field(name: &str, dtype: &str) -> FieldProfile {
        FieldProfile {
            name: name.to_owned(),
            data_type: dtype.to_owned(),
            null_ratio: Some(0.0),
            estimated_distinct_count: Some(100),
            top_values: vec![],
            semantic_role: None,
        }
    }

    #[test]
    fn detects_foreign_key_pattern() {
        let orders = TableProfile {
            table_name: "orders".to_owned(),
            estimated_rows: Some(1000),
            fields: vec![
                make_field("id", "INTEGER"),
                make_field("user_id", "INTEGER"),
            ],
        };
        let users = TableProfile {
            table_name: "users".to_owned(),
            estimated_rows: Some(100),
            fields: vec![make_field("id", "INTEGER")],
        };

        let report = analyze_relationships(&[orders, users], &[], None, None, None);
        assert_eq!(report.suggestions.len(), 1);
        assert_eq!(report.suggestions[0].left_table, "orders");
        assert_eq!(report.suggestions[0].left_column, "user_id");
        assert_eq!(report.suggestions[0].right_table, "users");
    }

    #[test]
    fn detects_same_name_relationship() {
        let events = TableProfile {
            table_name: "events".to_owned(),
            estimated_rows: Some(500),
            fields: vec![make_field("event_type", "VARCHAR")],
        };
        let event_types = TableProfile {
            table_name: "event_types".to_owned(),
            estimated_rows: Some(10),
            fields: vec![make_field("event_type", "VARCHAR")],
        };

        let report = analyze_relationships(&[events, event_types], &[], None, None, None);
        assert!(!report.suggestions.is_empty());
    }
}
