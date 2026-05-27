use serde::{Deserialize, Serialize};

use crate::domain::AnalysisIntent;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntentAnalysis {
    pub kind: String,
    pub intent: AnalysisIntent,
    pub metric: Option<String>,
    pub dimension: Option<String>,
    pub time_range: Option<String>,
    pub filters: Vec<String>,
    pub unknown_terms: Vec<String>,
    pub need_clarify: bool,
    pub clarify_question: Option<String>,
    pub confidence: f32,
    pub risk: Option<String>,
    pub ambiguity: Option<String>,
    pub question: Option<String>,
    pub repaired: bool,
    pub payload: Option<String>,
    pub warnings: Vec<String>,
}

impl Default for IntentAnalysis {
    fn default() -> Self {
        Self {
            kind: "analysis".to_owned(),
            intent: AnalysisIntent::OpenQuestion,
            metric: None,
            dimension: None,
            time_range: None,
            filters: Vec::new(),
            unknown_terms: Vec::new(),
            need_clarify: false,
            clarify_question: None,
            confidence: 0.0,
            risk: None,
            ambiguity: None,
            question: None,
            repaired: false,
            payload: None,
            warnings: Vec::new(),
        }
    }
}

pub struct IntentNormalizer;

impl IntentNormalizer {
    pub fn normalize_question(question: &str) -> String {
        normalize_text(question)
    }

    pub fn normalize_output(value: IntentAnalysis) -> IntentAnalysis {
        let mut normalized = value;
        normalized.kind = normalize_text(&normalized.kind);
        if normalized.kind.is_empty() {
            normalized.kind = "analysis".to_owned();
        }
        normalized.metric = normalized.metric.and_then(|value| normalize_slot(&value));
        normalized.dimension = normalized
            .dimension
            .and_then(|value| normalize_slot(&value));
        normalized.time_range = normalized
            .time_range
            .and_then(|value| normalize_slot(&value));
        normalized.filters = normalize_list(normalized.filters);
        normalized.unknown_terms = normalize_list(normalized.unknown_terms);
        normalized.clarify_question = normalized
            .clarify_question
            .and_then(|value| normalize_slot(&value));
        normalized.risk = normalized.risk.and_then(|value| normalize_slot(&value));
        normalized.ambiguity = normalized
            .ambiguity
            .and_then(|value| normalize_slot(&value));
        normalized.question = normalized.question.and_then(|value| normalize_slot(&value));
        normalized.payload = normalized.payload.and_then(|value| normalize_slot(&value));
        normalized.warnings = normalize_list(normalized.warnings);
        normalized.confidence = normalized.confidence.clamp(0.0, 1.0);
        normalized
    }
}

fn normalize_text(value: &str) -> String {
    value
        .trim()
        .replace('\u{3000}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_slot(value: &str) -> Option<String> {
    let value = normalize_text(value);
    if value.is_empty() { None } else { Some(value) }
}

fn normalize_list(values: Vec<String>) -> Vec<String> {
    values
        .into_iter()
        .filter_map(|value| normalize_slot(&value))
        .collect()
}
