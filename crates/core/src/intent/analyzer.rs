use crate::domain::AnalysisIntent;
use crate::ports::{
    LlmStreamEvent, SmallModelIntentCandidateRequest, SmallModelIntentClient,
    SmallModelIntentRepairRequest,
};

use super::feedback::IntentFeedback;
use super::normalizer::{IntentAnalysis, IntentNormalizer};
use super::scorer::IntentScorer;
use super::validator::{IntentValidationIssue, IntentValidationResult, IntentValidator};

pub struct IntentAnalyzer<C> {
    client: C,
    max_repair_rounds: u32,
}

impl<C> IntentAnalyzer<C>
where
    C: SmallModelIntentClient,
{
    pub fn new(client: C) -> Self {
        Self {
            client,
            max_repair_rounds: 1,
        }
    }

    pub fn analyze(
        &self,
        question: &str,
        context: &str,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> IntentAnalysis {
        let normalized_question = IntentNormalizer::normalize_question(question);
        let candidate_request = SmallModelIntentCandidateRequest {
            question: normalized_question,
            context: context.to_owned(),
            format_round: 0,
        };
        let candidate = match self.client.candidate_intent(candidate_request, events) {
            Ok(response) => match parse_candidate(&response.raw_output) {
                Ok(parsed) => parsed,
                Err(_) => {
                    let validation = IntentValidationResult {
                        issues: vec![IntentValidationIssue {
                            code: "format_error".to_owned(),
                            message: "format error".to_owned(),
                        }],
                    };
                    match self.repair(
                        question,
                        context,
                        &response.raw_output,
                        &build_feedback(&validation),
                        events,
                        0,
                    ) {
                        Some(parsed) => parsed,
                        None => return self.clarify(question, "format failed twice"),
                    }
                }
            },
            Err(_) => return self.clarify(question, "candidate failed"),
        };

        let analysis = IntentNormalizer::normalize_output(candidate);
        let validation = IntentValidator::validate(&analysis);
        let score = IntentScorer::score(&analysis, &validation);
        if should_clarify(&analysis, &validation, score) {
            return self.clarify_with_analysis(question, analysis, &validation, score);
        }

        analysis
    }

    fn repair(
        &self,
        question: &str,
        context: &str,
        previous_output: &str,
        feedback: &str,
        events: &mut dyn FnMut(LlmStreamEvent),
        round: u32,
    ) -> Option<IntentAnalysis> {
        if round >= self.max_repair_rounds {
            return None;
        }

        let request = SmallModelIntentRepairRequest {
            question: question.to_owned(),
            context: context.to_owned(),
            previous_output: previous_output.to_owned(),
            feedback: feedback.to_owned(),
            format_round: round,
        };
        let response = self.client.repair_intent(request, events).ok()?;
        if !response.repaired {
            return None;
        }
        parse_repair_payload(&response.payload).ok()
    }

    fn clarify(&self, question: &str, reason: &str) -> IntentAnalysis {
        IntentAnalysis {
            kind: "open_question".to_owned(),
            intent: AnalysisIntent::OpenQuestion,
            need_clarify: true,
            clarify_question: Some(format!("{question} ({reason})")),
            question: Some(question.to_owned()),
            warnings: vec![reason.to_owned()],
            ..IntentAnalysis::default()
        }
    }

    fn clarify_with_analysis(
        &self,
        question: &str,
        mut analysis: IntentAnalysis,
        validation: &IntentValidationResult,
        score: f32,
    ) -> IntentAnalysis {
        analysis.kind = "open_question".to_owned();
        analysis.intent = AnalysisIntent::OpenQuestion;
        analysis.need_clarify = true;
        if analysis.clarify_question.is_none() {
            analysis.clarify_question = Some(build_clarify_question(question, validation, score));
        }
        if analysis.question.is_none() {
            analysis.question = Some(question.to_owned());
        }
        analysis
    }
}

pub fn should_clarify(
    analysis: &IntentAnalysis,
    validation: &IntentValidationResult,
    score: f32,
) -> bool {
    if validation.issues.iter().any(|issue| {
        matches!(
            issue.code.as_str(),
            "missing_metric" | "missing_subject" | "missing_funnel_steps" | "missing_time_range"
        )
    }) {
        return true;
    }
    analysis.need_clarify || score < 0.5
}

fn build_feedback(validation: &IntentValidationResult) -> String {
    IntentFeedback::build(validation)
}

fn build_clarify_question(
    question: &str,
    validation: &IntentValidationResult,
    score: f32,
) -> String {
    let issue = validation
        .issues
        .first()
        .map(|item| item.message.clone())
        .unwrap_or_else(|| "need clarification".to_owned());
    format!("{question} - {issue} (score={score:.2})")
}

fn parse_candidate(raw: &str) -> Result<IntentAnalysis, ()> {
    let json = extract_json_object(raw).ok_or(())?;
    let value: serde_json::Value = serde_json::from_str(&json).map_err(|_| ())?;

    let kind = string_field(&value, "kind").unwrap_or_else(|| "analysis".to_owned());
    let intent = parse_intent(&value).unwrap_or(AnalysisIntent::OpenQuestion);
    let metric = string_field(&value, "metric");
    let dimension = string_field(&value, "dimension");
    let time_range = string_field(&value, "time_range");
    let filters = list_field(&value, "filters");
    let unknown_terms = list_field(&value, "unknown_terms");
    let need_clarify = value
        .get("need_clarify")
        .and_then(|item| item.as_bool())
        .unwrap_or(false);
    let clarify_question = first_present_string(&value, &["question", "clarify_question"]);
    let confidence = value
        .get("confidence")
        .and_then(|item| item.as_f64())
        .unwrap_or(0.0) as f32;
    let risk = first_present_string(&value, &["risk"]);
    let ambiguity = first_present_string(&value, &["ambiguity"]);
    let warnings = list_field(&value, "warnings");

    Ok(IntentAnalysis {
        kind,
        intent,
        metric,
        dimension,
        time_range,
        filters,
        unknown_terms,
        need_clarify,
        clarify_question,
        confidence,
        risk,
        ambiguity,
        question: first_present_string(&value, &["question_text", "question"]),
        repaired: value
            .get("repaired")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
        payload: string_field(&value, "payload"),
        warnings,
    })
}

fn parse_repair_payload(raw: &str) -> Result<IntentAnalysis, ()> {
    let json: serde_json::Value = serde_json::from_str(raw).map_err(|_| ())?;
    if json.get("repaired").and_then(|item| item.as_bool()) == Some(true) {
        let payload = json
            .get("payload")
            .and_then(|item| item.as_str())
            .ok_or(())?;
        return parse_candidate(payload);
    }
    parse_candidate(raw)
}

fn parse_intent(value: &serde_json::Value) -> Option<AnalysisIntent> {
    value
        .get("intent")
        .and_then(|item| item.as_str())
        .and_then(|value| value.parse::<AnalysisIntent>().ok())
}

fn extract_json_object(raw: &str) -> Option<String> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    Some(raw[start..=end].to_owned())
}

fn string_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|item| item.as_str())
        .map(ToOwned::to_owned)
}

fn first_present_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(value) = string_field(value, key) {
            return Some(value);
        }
    }
    None
}

fn list_field(value: &serde_json::Value, key: &str) -> Vec<String> {
    match value.get(key) {
        Some(item) if item.is_array() => item
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect(),
        Some(item) => item
            .as_str()
            .map(|value| {
                value
                    .split(',')
                    .map(|item| item.trim())
                    .filter(|item| !item.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentCandidateProtocol {
    pub raw_output: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{CoreResult, LlmStreamEvent, LlmSummarizeRequest, LlmSummary};
    use std::cell::RefCell;

    #[derive(Default)]
    struct ScriptedClient {
        summaries: RefCell<Vec<CoreResult<LlmSummary>>>,
    }

    impl ScriptedClient {
        fn with_candidate(outputs: Vec<CoreResult<LlmSummary>>) -> Self {
            Self {
                summaries: RefCell::new(outputs),
            }
        }

        fn with_candidate_and_repair(
            candidates: Vec<CoreResult<LlmSummary>>,
            repairs: Vec<CoreResult<LlmSummary>>,
        ) -> Self {
            let mut outputs = candidates;
            outputs.extend(repairs);
            Self {
                summaries: RefCell::new(outputs),
            }
        }
    }

    impl crate::ports::LlmClient for ScriptedClient {
        fn summarize(
            &self,
            _request: LlmSummarizeRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<LlmSummary> {
            self.summaries.borrow_mut().remove(0)
        }
    }

    impl crate::ports::SmallModelIntentClient for ScriptedClient {
        fn candidate_intent(
            &self,
            _request: crate::ports::SmallModelIntentCandidateRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::ports::SmallModelIntentCandidateResponse> {
            Ok(crate::ports::SmallModelIntentCandidateResponse {
                raw_output: self.summaries.borrow_mut().remove(0)?.conclusion_json,
            })
        }

        fn repair_intent(
            &self,
            _request: crate::ports::SmallModelIntentRepairRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::ports::SmallModelIntentRepairResponse> {
            let repair = self.summaries.borrow_mut().remove(0)?;
            let value: serde_json::Value = serde_json::from_str(&repair.conclusion_json)
                .map_err(|_| crate::ports::CoreError::Llm("invalid repair payload".to_owned()))?;
            Ok(crate::ports::SmallModelIntentRepairResponse {
                repaired: value
                    .get("repaired")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false),
                payload: value
                    .get("payload")
                    .and_then(|item| item.as_str())
                    .unwrap_or_default()
                    .to_owned(),
            })
        }
    }

    fn candidate(json: &str) -> CoreResult<LlmSummary> {
        Ok(LlmSummary {
            answer_text: String::new(),
            conclusion_json: json.to_owned(),
        })
    }

    fn repair(json: &str) -> CoreResult<LlmSummary> {
        Ok(LlmSummary {
            answer_text: String::new(),
            conclusion_json: json.to_owned(),
        })
    }

    fn run_analyzer(client: ScriptedClient, question: &str) -> IntentAnalysis {
        let analyzer = IntentAnalyzer::new(client);
        let mut sink = |_event: LlmStreamEvent| {};
        analyzer.analyze(question, "project_id=1", &mut sink)
    }

    #[test]
    fn accepts_valid_candidate_directly() {
        let analysis = run_analyzer(
            ScriptedClient::with_candidate(vec![candidate(
                r#"{"kind":"analysis","intent":"trend","metric":"orders","dimension":"channel","time_range":"30d","filters":[],"unknown_terms":[],"need_clarify":false,"confidence":0.9,"risk":"low","ambiguity":"","question":""}"#,
            )]),
            "show trend",
        );

        assert_eq!(analysis.intent, AnalysisIntent::Trend);
        assert_eq!(analysis.kind, "analysis");
        assert_eq!(analysis.metric.as_deref(), Some("orders"));
        assert!(!analysis.need_clarify);
    }

    #[test]
    fn repairs_first_invalid_candidate_successfully() {
        let analysis = run_analyzer(
            ScriptedClient::with_candidate_and_repair(
                vec![candidate("not json")],
                vec![repair(
                    r#"{"repaired":true,"payload":"{\"kind\":\"breakdown\",\"intent\":\"breakdown\",\"metric\":\"orders\",\"dimension\":\"channel\",\"time_range\":\"30d\",\"filters\":\"step_a, step_b\",\"unknown_terms\":\"\",\"need_clarify\":false,\"confidence\":0.7,\"risk\":\"low\",\"ambiguity\":\"\",\"question\":\"\"}"}"#,
                )],
            ),
            "breakdown by channel",
        );

        assert_eq!(analysis.intent, AnalysisIntent::Breakdown);
        assert_eq!(analysis.kind, "breakdown");
        assert_eq!(analysis.dimension.as_deref(), Some("channel"));
        assert_eq!(
            analysis.filters,
            vec!["step_a".to_owned(), "step_b".to_owned()]
        );
    }

    #[test]
    fn two_format_failures_trigger_clarification() {
        let analysis = run_analyzer(
            ScriptedClient::with_candidate(vec![candidate("bad"), candidate("still bad")]),
            "show trend",
        );

        assert!(analysis.need_clarify);
        assert_eq!(analysis.intent, AnalysisIntent::OpenQuestion);
    }

    #[test]
    fn funnel_and_retention_missing_key_slots_clarify() {
        let funnel = run_analyzer(
            ScriptedClient::with_candidate(vec![candidate(
                r#"{"kind":"analysis","intent":"funnel","metric":"","dimension":"","time_range":"","filters":[],"unknown_terms":[],"need_clarify":false,"confidence":0.8,"risk":"medium","ambiguity":"steps","question":""}"#,
            )]),
            "funnel",
        );
        let retention = run_analyzer(
            ScriptedClient::with_candidate(vec![candidate(
                r#"{"kind":"analysis","intent":"retention","metric":"","dimension":"","time_range":"","filters":[],"unknown_terms":[],"need_clarify":false,"confidence":0.8,"risk":"medium","ambiguity":"subject","question":""}"#,
            )]),
            "retention",
        );

        assert!(funnel.need_clarify);
        assert!(retention.need_clarify);
    }

    #[test]
    fn program_score_can_override_high_model_confidence() {
        let analysis = run_analyzer(
            ScriptedClient::with_candidate(vec![candidate(
                r#"{"kind":"analysis","intent":"trend","metric":"","dimension":"","time_range":"","filters":["x"],"unknown_terms":["x"],"need_clarify":false,"confidence":0.99,"risk":"high","ambiguity":"time_range","question":""}"#,
            )]),
            "trend",
        );

        assert!(analysis.need_clarify);
    }

    #[test]
    fn parses_repair_envelope_with_string_payload() {
        let analysis = run_analyzer(
            ScriptedClient::with_candidate_and_repair(
                vec![candidate("bad")],
                vec![repair(
                    r#"{"repaired":true,"payload":"{\"kind\":\"analysis\",\"intent\":\"trend\",\"metric\":\"orders\",\"dimension\":\"channel\",\"time_range\":\"30d\",\"filters\":[],\"unknown_terms\":[],\"need_clarify\":false,\"confidence\":0.8,\"risk\":\"low\",\"ambiguity\":\"\",\"question\":\"\"}"}"#,
                )],
            ),
            "trend",
        );

        assert_eq!(analysis.kind, "analysis");
        assert_eq!(analysis.intent, AnalysisIntent::Trend);
    }
}
