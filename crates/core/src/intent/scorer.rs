use crate::domain::AnalysisIntent;

use super::normalizer::IntentAnalysis;
use super::validator::IntentValidationResult;

pub struct IntentScorer;

impl IntentScorer {
    pub fn score(analysis: &IntentAnalysis, validation: &IntentValidationResult) -> f32 {
        let mut score = 0.25;

        if analysis.intent != AnalysisIntent::OpenQuestion {
            score += 0.20;
        }

        if analysis.metric.is_some() {
            score += 0.15;
        }

        if analysis.dimension.is_some() || matches!(analysis.intent, AnalysisIntent::Trend) {
            score += 0.10;
        }

        if analysis.time_range.is_some() {
            score += 0.10;
        }

        if !matches!(analysis.intent, AnalysisIntent::OpenQuestion) {
            score += 0.15;
        }

        if analysis.unknown_terms.is_empty() {
            score += 0.05;
        }

        if analysis.risk.as_deref() == Some("low") {
            score += 0.05;
        }

        if analysis.ambiguity.as_deref().unwrap_or_default().is_empty() {
            score += 0.03;
        }

        if analysis.need_clarify {
            score -= 0.08;
        }

        score += analysis.confidence.clamp(0.0, 1.0).min(0.05);

        if !validation.issues.is_empty() {
            score -= 0.20_f32.min(validation.issues.len() as f32 * 0.05);
        }

        score.clamp(0.0, 1.0)
    }
}
