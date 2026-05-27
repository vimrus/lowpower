use serde::{Deserialize, Serialize};

use crate::ports::{CoreError, CoreResult};

pub trait SemanticCorrectionModel {
    fn complete(&self, prompt: &str) -> CoreResult<String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectionContext {
    pub user_query: String,
    pub metric_terms: Vec<String>,
    pub dimension_terms: Vec<String>,
    pub default_time_range: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedIntent {
    pub intent: String,
    pub metric: Option<String>,
    pub dimensions: Vec<String>,
    pub time_range: Option<String>,
    pub filters: Vec<String>,
    pub assumptions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Critique {
    pub ambiguities: Vec<String>,
    pub missing_slots: Vec<String>,
    pub possible_misunderstandings: Vec<String>,
    pub risk_level: CorrectionRisk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionRisk {
    Low,
    Medium,
    High,
}

impl std::str::FromStr for CorrectionRisk {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "low" | "Low" => Ok(CorrectionRisk::Low),
            "medium" | "Medium" => Ok(CorrectionRisk::Medium),
            "high" | "High" => Ok(CorrectionRisk::High),
            other => Err(format!("unknown correction risk: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rewrite {
    pub corrected_query: String,
    pub applied_defaults: Vec<String>,
    pub user_visible_question: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    pub changed_user_intent: bool,
    pub need_user_confirmation: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectionResult {
    pub parsed: ParsedIntent,
    pub critique: Critique,
    pub rewrite: Rewrite,
    pub verification: Verification,
}

impl CorrectionResult {
    pub fn should_ask_user(&self) -> bool {
        self.verification.need_user_confirmation
            || self.verification.changed_user_intent
            || self.critique.risk_level == CorrectionRisk::High
    }
}

pub struct SemanticCorrector<M> {
    model: M,
}

impl<M> SemanticCorrector<M>
where
    M: SemanticCorrectionModel,
{
    pub fn new(model: M) -> Self {
        Self { model }
    }

    pub fn correct(&self, context: CorrectionContext) -> CoreResult<CorrectionResult> {
        let parsed = self.call_json(&parser_prompt(&context))?;
        let critique = self.call_json(&critic_prompt(&context, &parsed))?;
        let rewrite = self.call_json(&rewriter_prompt(&context, &parsed, &critique))?;
        let verification =
            self.call_json(&verifier_prompt(&context, &parsed, &critique, &rewrite))?;

        Ok(CorrectionResult {
            parsed,
            critique,
            rewrite,
            verification,
        })
    }

    fn call_json<T>(&self, prompt: &str) -> CoreResult<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        let raw = self.model.complete(prompt)?;
        let json = extract_json_object(&raw)?;
        serde_json::from_str(&json)
            .map_err(|error| CoreError::Llm(format!("invalid semantic correction json: {error}")))
    }
}

pub fn extract_json_object(raw: &str) -> CoreResult<String> {
    let start = raw.find('{').ok_or_else(|| {
        CoreError::Llm("semantic correction json object start not found".to_owned())
    })?;
    let end = raw.rfind('}').ok_or_else(|| {
        CoreError::Llm("semantic correction json object end not found".to_owned())
    })?;
    Ok(raw[start..=end].to_owned())
}

pub fn parser_prompt(context: &CorrectionContext) -> String {
    format!(
        concat!(
            "你是 Growthing 的数据分析语义解析器。只输出 JSON，不要解释。\n",
            "用户问题:\n{user_query}\n\n",
            "可用指标术语:\n{metric_terms:?}\n\n",
            "可用维度术语:\n{dimension_terms:?}\n\n",
            "输出 JSON schema:\n",
            "{{\"intent\":\"metric_analysis|trend|breakdown|retention|funnel|open_question\",",
            "\"metric\":null,\"dimensions\":[],\"time_range\":null,\"filters\":[],\"assumptions\":[]}}\n"
        ),
        user_query = context.user_query,
        metric_terms = context.metric_terms,
        dimension_terms = context.dimension_terms
    )
}

pub fn critic_prompt(context: &CorrectionContext, parsed: &ParsedIntent) -> String {
    format!(
        concat!(
            "你是 Growthing 的语义纠偏审查器。判断用户问题是否存在歧义、缺失条件或可能误解。\n",
            "只输出 JSON，不要解释。\n\n",
            "用户原话:\n{user_query}\n\n",
            "解析结果:\n{parsed:#?}\n\n",
            "默认时间范围:\n{default_time_range}\n\n",
            "输出 JSON schema:\n",
            "{{\"ambiguities\":[],\"missing_slots\":[],\"possible_misunderstandings\":[],",
            "\"risk_level\":\"low|medium|high\"}}\n"
        ),
        user_query = context.user_query,
        parsed = parsed,
        default_time_range = context.default_time_range
    )
}

pub fn rewriter_prompt(
    context: &CorrectionContext,
    parsed: &ParsedIntent,
    critique: &Critique,
) -> String {
    format!(
        concat!(
            "你是 Growthing 的保守改写器。只能补充明确默认值，不能替用户做业务选择。\n",
            "如果存在高风险歧义，生成澄清问题，不要强行改写。只输出 JSON。\n\n",
            "用户原话:\n{user_query}\n\n",
            "解析结果:\n{parsed:#?}\n\n",
            "审查结果:\n{critique:#?}\n\n",
            "输出 JSON schema:\n",
            "{{\"corrected_query\":\"\",\"applied_defaults\":[],\"user_visible_question\":null}}\n"
        ),
        user_query = context.user_query,
        parsed = parsed,
        critique = critique
    )
}

pub fn verifier_prompt(
    context: &CorrectionContext,
    parsed: &ParsedIntent,
    critique: &Critique,
    rewrite: &Rewrite,
) -> String {
    format!(
        concat!(
            "你是 Growthing 的意图一致性验证器。判断改写是否改变了用户原意。只输出 JSON。\n\n",
            "用户原话:\n{user_query}\n\n",
            "解析结果:\n{parsed:#?}\n\n",
            "审查结果:\n{critique:#?}\n\n",
            "改写结果:\n{rewrite:#?}\n\n",
            "输出 JSON schema:\n",
            "{{\"changed_user_intent\":false,\"need_user_confirmation\":false,\"reason\":\"\"}}\n"
        ),
        user_query = context.user_query,
        parsed = parsed,
        critique = critique,
        rewrite = rewrite
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeModel {
        outputs: Vec<String>,
    }

    impl SemanticCorrectionModel for FakeModel {
        fn complete(&self, prompt: &str) -> CoreResult<String> {
            if prompt.contains("语义解析器") {
                Ok(self.outputs[0].clone())
            } else if prompt.contains("语义纠偏审查器") {
                Ok(self.outputs[1].clone())
            } else if prompt.contains("保守改写器") {
                Ok(self.outputs[2].clone())
            } else {
                Ok(self.outputs[3].clone())
            }
        }
    }

    #[test]
    fn asks_user_when_risk_is_high() {
        let corrector = SemanticCorrector::new(FakeModel {
            outputs: vec![
                r#"{"intent":"retention","metric":"留存","dimensions":["渠道"],"time_range":null,"filters":[],"assumptions":[]}"#.to_owned(),
                r#"{"ambiguities":["留存口径不明确"],"missing_slots":["time_range"],"possible_misunderstandings":["可能是次日、7日或30日留存"],"risk_level":"high"}"#.to_owned(),
                r#"{"corrected_query":"按渠道分析留存","applied_defaults":[],"user_visible_question":"你想看次日留存、7日留存，还是30日留存？"}"#.to_owned(),
                r#"{"changed_user_intent":false,"need_user_confirmation":true,"reason":"留存口径需要确认"}"#.to_owned(),
            ],
        });

        let result = corrector
            .correct(CorrectionContext {
                user_query: "看一下最近留存按渠道怎么样".to_owned(),
                metric_terms: vec!["次日留存".to_owned(), "7日留存".to_owned()],
                dimension_terms: vec!["渠道".to_owned()],
                default_time_range: "最近30天".to_owned(),
            })
            .unwrap();

        assert!(result.should_ask_user());
        assert_eq!(result.critique.risk_level, CorrectionRisk::High);
    }

    #[test]
    fn extracts_json_from_model_text() {
        let json = extract_json_object("prefix {\"ok\":true} suffix").unwrap();
        assert_eq!(json, "{\"ok\":true}");
    }
}
