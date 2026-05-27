use crate::domain::AnalysisIntent;

use super::normalizer::IntentAnalysis;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentValidationIssue {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentValidationResult {
    pub issues: Vec<IntentValidationIssue>,
}

pub struct IntentValidator;

impl IntentValidator {
    pub fn validate(analysis: &IntentAnalysis) -> IntentValidationResult {
        let mut issues = Vec::new();

        if analysis.kind.trim().is_empty() {
            issues.push(IntentValidationIssue {
                code: "missing_kind".to_owned(),
                message: "kind is required".to_owned(),
            });
        }

        if analysis.intent == AnalysisIntent::OpenQuestion && !analysis.need_clarify {
            issues.push(IntentValidationIssue {
                code: "open_question_without_clarify".to_owned(),
                message: "open question should request clarification".to_owned(),
            });
        }

        if analysis.need_clarify && analysis.clarify_question.is_none() {
            issues.push(IntentValidationIssue {
                code: "missing_clarify_question".to_owned(),
                message: "clarification requested without a question".to_owned(),
            });
        }

        if analysis.intent != AnalysisIntent::OpenQuestion {
            if analysis.metric.is_none() {
                issues.push(IntentValidationIssue {
                    code: "missing_metric".to_owned(),
                    message: "required metric is missing".to_owned(),
                });
            }
            if analysis.time_range.is_none() {
                issues.push(IntentValidationIssue {
                    code: "missing_time_range".to_owned(),
                    message: "time range is required".to_owned(),
                });
            }
        }

        if analysis.intent == AnalysisIntent::Retention && analysis.dimension.is_none() {
            issues.push(IntentValidationIssue {
                code: "missing_subject".to_owned(),
                message: "retention requires a subject or cohort field".to_owned(),
            });
        }

        if analysis.intent == AnalysisIntent::Funnel && analysis.filters.is_empty() {
            issues.push(IntentValidationIssue {
                code: "missing_funnel_steps".to_owned(),
                message: "funnel requires behavior steps".to_owned(),
            });
        }

        if analysis
            .question
            .as_deref()
            .is_some_and(|value| value.is_empty())
        {
            issues.push(IntentValidationIssue {
                code: "empty_question".to_owned(),
                message: "question cannot be empty".to_owned(),
            });
        }

        IntentValidationResult { issues }
    }

    pub fn is_valid(result: &IntentValidationResult) -> bool {
        result.issues.is_empty()
    }
}
