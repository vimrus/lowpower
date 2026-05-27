use crate::domain::{FieldProfile, SemanticRoleKind, TableProfile, UserHint};
use crate::ports::LlmClient;
use crate::ports::{LlmClassifyRequest, LlmStreamEvent};

#[derive(Debug, Clone)]
pub struct ColumnAnalysis {
    pub column_name: String,
    pub data_type: String,
    pub role: SemanticRoleKind,
    pub confidence: f32,
    pub evidence: Vec<String>,
    pub needs_user_input: bool,
    pub user_question: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TableAnalysisReport {
    pub table_name: String,
    pub estimated_rows: Option<u64>,
    pub columns: Vec<ColumnAnalysis>,
}

pub fn analyze_table(
    profile: &TableProfile,
    hints: &[UserHint],
    llm: Option<&dyn LlmClient>,
) -> TableAnalysisReport {
    let mut columns = Vec::new();

    for field in &profile.fields {
        // Stage 1: check user hints
        let hint = hints.iter().find(|h| {
            h.column_name.as_deref() == Some(&field.name) && h.hint_type == "semantic_override"
        });

        if let Some(hint) = hint {
            if let Ok(role) = hint.content.parse::<SemanticRoleKind>() {
                columns.push(ColumnAnalysis {
                    column_name: field.name.clone(),
                    data_type: field.data_type.clone(),
                    role,
                    confidence: 1.0,
                    evidence: vec![format!("用户指定: {}", hint.content)],
                    needs_user_input: false,
                    user_question: None,
                });
                continue;
            }
        }

        // Stage 2: rule layer
        let candidates = rule_candidates(field);
        let (role, confidence, evidence, needs_user) = resolve_candidates(&candidates);

        // Stage 3: LLM adjudication for uncertain columns
        let (role, confidence, evidence, needs_user) = if needs_user && llm.is_some() {
            adjudicate_with_llm(llm.unwrap(), field, &candidates)
                .unwrap_or((role, confidence, evidence, true))
        } else {
            (role, confidence, evidence, needs_user)
        };

        let user_question = if needs_user {
            Some(build_clarify_question(field, &candidates))
        } else {
            None
        };

        columns.push(ColumnAnalysis {
            column_name: field.name.clone(),
            data_type: field.data_type.clone(),
            role,
            confidence,
            evidence,
            needs_user_input: needs_user,
            user_question,
        });
    }

    TableAnalysisReport {
        table_name: profile.table_name.clone(),
        estimated_rows: profile.estimated_rows,
        columns,
    }
}

#[derive(Debug, Clone)]
struct RuleCandidate {
    role: SemanticRoleKind,
    weight: f32,
    evidence: String,
}

fn rule_candidates(field: &FieldProfile) -> Vec<RuleCandidate> {
    let mut candidates = Vec::new();
    let name = field.name.to_ascii_lowercase();
    let dtype = field.data_type.to_ascii_uppercase();

    // --- column name rules (weight 0.4) ---
    if name.contains("time") || name.contains("date") || name.ends_with("_at") {
        candidates.push(RuleCandidate {
            role: SemanticRoleKind::Time,
            weight: 0.6,
            evidence: "column name suggests temporal meaning".to_owned(),
        });
    }
    if name == "id"
        || name.ends_with("_id")
        || name.contains("user_id")
        || name.contains("account_id")
    {
        candidates.push(RuleCandidate {
            role: SemanticRoleKind::SubjectId,
            weight: 0.4,
            evidence: format!("column name '{name}' suggests entity identifier"),
        });
    }
    if name.contains("status") || name.contains("state") {
        candidates.push(RuleCandidate {
            role: SemanticRoleKind::State,
            weight: 0.35,
            evidence: format!("column name '{name}' suggests status or state"),
        });
    }
    if name.contains("event") || name.contains("action") || name.contains("behavior") {
        candidates.push(RuleCandidate {
            role: SemanticRoleKind::Behavior,
            weight: 0.35,
            evidence: format!("column name '{name}' suggests behavior/event"),
        });
    }

    // --- data type rules (weight 0.2) ---
    match dtype.as_str() {
        "INTEGER" | "INT" | "BIGINT" | "SMALLINT" | "TINYINT" | "DOUBLE" | "FLOAT" | "REAL"
        | "DECIMAL" | "NUMERIC" => {
            candidates.push(RuleCandidate {
                role: SemanticRoleKind::NumericMeasure,
                weight: 0.2,
                evidence: "numeric type suggests a measure".to_owned(),
            });
        }
        "BOOLEAN" | "VARCHAR" | "TEXT" | "STRING" => {
            candidates.push(RuleCandidate {
                role: SemanticRoleKind::CategoricalDimension,
                weight: 0.15,
                evidence: "text-like type suggests categorical dimension".to_owned(),
            });
        }
        _ => {}
    }

    // --- value shape rules (weight 0.3) ---
    if let Some(distinct) = field.estimated_distinct_count {
        if distinct <= 20 && !field.top_values.is_empty() {
            // Few distinct values → likely categorical/enum
            let has_existing_cat = candidates.iter().any(|c| {
                matches!(
                    c.role,
                    SemanticRoleKind::CategoricalDimension
                        | SemanticRoleKind::State
                        | SemanticRoleKind::Behavior
                )
            });
            if !has_existing_cat {
                candidates.push(RuleCandidate {
                    role: SemanticRoleKind::CategoricalDimension,
                    weight: 0.3,
                    evidence: format!("only {distinct} distinct values suggests categorical"),
                });
            }
        }
    }

    if field.top_values.len() >= 3 && dtype.contains("INT")
        || dtype.contains("FLOAT")
        || dtype.contains("DOUBLE")
        || dtype.contains("DECIMAL")
        || dtype.contains("NUMERIC")
    {
        // Check if top values look numeric (not just small ints)
        let all_numeric = field.top_values.iter().all(|v| v.parse::<f64>().is_ok());
        if all_numeric && field.top_values.len() > 3 {
            candidates.push(RuleCandidate {
                role: SemanticRoleKind::NumericMeasure,
                weight: 0.25,
                evidence: "top values are all numeric".to_owned(),
            });
        }
    }

    if candidates.is_empty() {
        candidates.push(RuleCandidate {
            role: SemanticRoleKind::Unknown,
            weight: 0.0,
            evidence: "no strong signal found".to_owned(),
        });
    }

    candidates
}

fn resolve_candidates(candidates: &[RuleCandidate]) -> (SemanticRoleKind, f32, Vec<String>, bool) {
    if candidates.len() == 1 && candidates[0].role == SemanticRoleKind::Unknown {
        return (
            SemanticRoleKind::Unknown,
            0.1,
            vec![candidates[0].evidence.clone()],
            true,
        );
    }

    // Aggregate weights by role
    use std::collections::HashMap;
    let mut role_scores: HashMap<SemanticRoleKind, (f32, Vec<String>)> = HashMap::new();
    for c in candidates {
        let entry = role_scores.entry(c.role).or_insert((0.0, Vec::new()));
        entry.0 += c.weight;
        entry.1.push(c.evidence.clone());
    }

    // Find best
    let mut best_role = SemanticRoleKind::Unknown;
    let mut best_score = 0.0f32;
    let mut best_evidence = Vec::new();

    for (role, (score, evidence)) in &role_scores {
        if *score > best_score {
            best_score = *score;
            best_role = *role;
            best_evidence = evidence.clone();
        }
    }

    // Check if there's a close second
    let has_competitor = role_scores
        .iter()
        .any(|(r, (s, _))| *r != best_role && *s > best_score * 0.7);

    let confidence = if has_competitor {
        best_score.min(0.55)
    } else {
        best_score.min(0.95)
    };

    let needs_user = confidence < 0.6;

    (best_role, confidence, best_evidence, needs_user)
}

fn adjudicate_with_llm(
    llm: &dyn LlmClient,
    field: &FieldProfile,
    candidates: &[RuleCandidate],
) -> Option<(SemanticRoleKind, f32, Vec<String>, bool)> {
    let candidate_str: Vec<String> = candidates.iter().map(|c| format!("{}", c.role)).collect();
    let top_values_str = field.top_values.join(", ");

    let prompt = format!(
        "你是数据语义分类器。只输出 JSON。\n\
         列: {}\n类型: {}\n样本值: [{}]\n去重数: {}\n空值率: {}\n候选: [{}]\n\n\
         输出: {{\"label\":\"<候选之一>\",\"confidence\":0.XX,\"reason\":\"<一句话>\"}}",
        field.name,
        field.data_type,
        top_values_str,
        field
            .estimated_distinct_count
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".to_owned()),
        field
            .null_ratio
            .map(|r| format!("{:.2}", r))
            .unwrap_or_else(|| "?".to_owned()),
        candidate_str.join(", "),
    );

    let mut sink = |_event: LlmStreamEvent| {};
    let request = LlmClassifyRequest {
        user_message: prompt,
        project_id: None,
        context: String::new(),
    };

    match llm.classify(request, &mut sink) {
        Ok(response) => {
            if let Some((role, confidence, reason)) =
                parse_llm_semantic_response(&response.notes.join("; "))
            {
                Some((role, confidence, vec![reason], confidence < 0.6))
            } else {
                None
            }
        }
        Err(_) => None,
    }
}

fn parse_llm_semantic_response(raw: &str) -> Option<(SemanticRoleKind, f32, String)> {
    let json_str = raw
        .find('{')
        .and_then(|start| raw.rfind('}').map(|end| &raw[start..=end]))?;
    let value: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let label = value.get("label")?.as_str()?;
    let role: SemanticRoleKind = label.parse().ok()?;
    let confidence = value.get("confidence")?.as_f64()? as f32;
    let reason = value
        .get("reason")?
        .as_str()
        .unwrap_or("LLM classified")
        .to_owned();
    Some((role, confidence, reason))
}

fn build_clarify_question(field: &FieldProfile, candidates: &[RuleCandidate]) -> String {
    let roles: Vec<String> = candidates.iter().map(|c| c.role.to_string()).collect();
    format!(
        "\"{}\" 无法确定语义角色，候选: [{}]，取值示例: [{}]",
        field.name,
        roles.join(", "),
        field
            .top_values
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_field(name: &str, dtype: &str) -> FieldProfile {
        FieldProfile {
            name: name.to_owned(),
            data_type: dtype.to_owned(),
            null_ratio: Some(0.0),
            estimated_distinct_count: Some(100),
            top_values: vec!["a".to_owned(), "b".to_owned()],
            semantic_role: None,
        }
    }

    #[test]
    fn identifies_time_column() {
        let profile = TableProfile {
            table_name: "t".to_owned(),
            estimated_rows: Some(100),
            fields: vec![make_field("created_at", "TIMESTAMP")],
        };
        let report = analyze_table(&profile, &[], None);
        assert_eq!(report.columns[0].role, SemanticRoleKind::Time);
        assert!(report.columns[0].confidence > 0.5);
    }

    #[test]
    fn identifies_subject_id_column() {
        let profile = TableProfile {
            table_name: "t".to_owned(),
            estimated_rows: Some(100),
            fields: vec![make_field("user_id", "VARCHAR")],
        };
        let report = analyze_table(&profile, &[], None);
        assert_eq!(report.columns[0].role, SemanticRoleKind::SubjectId);
    }

    #[test]
    fn hint_overrides_rules() {
        let profile = TableProfile {
            table_name: "t".to_owned(),
            estimated_rows: Some(100),
            fields: vec![make_field("amount", "VARCHAR")],
        };
        let hint = UserHint {
            id: "h1".to_owned(),
            table_name: Some("t".to_owned()),
            column_name: Some("amount".to_owned()),
            hint_type: "semantic_override".to_owned(),
            content: "NumericMeasure".to_owned(),
            evidence_strength: "user_stated".to_owned(),
            created_at: None,
            updated_at: None,
        };
        let report = analyze_table(&profile, &[hint], None);
        assert_eq!(report.columns[0].role, SemanticRoleKind::NumericMeasure);
        assert!((report.columns[0].confidence - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn fallback_to_unknown_for_ambiguous() {
        let profile = TableProfile {
            table_name: "t".to_owned(),
            estimated_rows: Some(100),
            fields: vec![FieldProfile {
                name: "xyz".to_owned(),
                data_type: "VARCHAR".to_owned(),
                null_ratio: Some(0.0),
                estimated_distinct_count: Some(5000),
                top_values: vec![],
                semantic_role: None,
            }],
        };
        let report = analyze_table(&profile, &[], None);
        assert!(matches!(
            report.columns[0].role,
            SemanticRoleKind::CategoricalDimension | SemanticRoleKind::Unknown
        ));
    }
}
