use app_core::agent::{AgentClassification, AgentCritique, AgentPlan};
use app_core::{LlmClassifyRequest, LlmNameTableRequest};

#[allow(dead_code)]
pub fn build_llm_classification_prompt(request: &LlmClassifyRequest) -> String {
    format!(
        concat!(
            "你是 Growthing 的安全分类器。只输出扁平对象，禁止解释。\n",
            "协议: {{\"kind\":\"analysis|clarification_reply|report_request|project_status|unsupported\",\"need_clarify\":false,\"confidence\":0.91}}\n",
            "字段要短，必须是单行输出，禁止 JSON 外文本。\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "PROJECT_ID:\n{project_id:?}\n\n",
            "CONTEXT:\n{context}\n"
        ),
        user_message = request.user_message,
        project_id = request.project_id,
        context = request.context
    )
}

pub fn build_slot_fill_prompt(
    question: &str,
    reduced_context: &str,
    known_terms: &[String],
    allowed_intents: &[&str],
) -> String {
    let known_terms = if known_terms.is_empty() {
        "[]".to_owned()
    } else {
        known_terms.join(",")
    };
    let allowed_intents = allowed_intents.join(",");
    format!(
        concat!(
            "你是 Growthing 的槽位抽取器。只输出扁平对象，禁止解释。\n",
            "协议: {{\"intent\":\"retention\",\"metric\":\"new_users\",\"dimension\":\"channel\",\"time_range\":\"30d\",\"missing\":\"\"}}\n",
            "missing 用英文逗号分隔，字段允许空字符串。\n\n",
            "QUESTION:\n{question}\n\n",
            "CONTEXT:\n{reduced_context}\n\n",
            "KNOWN_TERMS:\n{known_terms}\n\n",
            "ALLOWED_INTENTS:\n{allowed_intents}\n"
        ),
        question = question,
        reduced_context = reduced_context,
        known_terms = known_terms,
        allowed_intents = allowed_intents
    )
}

#[allow(dead_code)]
pub fn build_critique_prompt(candidate: &str, validation_errors: &[String]) -> String {
    let validation_errors = if validation_errors.is_empty() {
        "[]".to_owned()
    } else {
        validation_errors.join("\n")
    };
    format!(
        concat!(
            "你是 Growthing 的审查器。只输出扁平对象，禁止解释。\n",
            "协议: {{\"risk\":\"medium\",\"ambiguity\":\"time_range\",\"question\":\"你想分析最近 30 天还是自然月？\"}}\n",
            "question 为空表示不需要追问。\n\n",
            "CANDIDATE:\n{candidate}\n\n",
            "VALIDATION_ERRORS:\n{validation_errors}\n"
        ),
        candidate = candidate,
        validation_errors = validation_errors
    )
}

pub fn build_agent_classification_prompt(request: &app_core::AgentTurnRequest) -> String {
    format!(
        concat!(
            "你是 Growthing TUI agent 的分类器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"kind\":\"analysis|clarification_reply|report_request|project_status|unsupported\",\"notes\":[]}}\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "PROJECT_ID:\n{project_id:?}\n\n",
            "CONTEXT:\n{context:?}\n"
        ),
        user_message = request.user_message,
        project_id = request.project_id,
        context = request.context
    )
}

pub fn build_agent_plan_prompt(
    request: &app_core::AgentTurnRequest,
    classification: &AgentClassification,
) -> String {
    format!(
        concat!(
            "你是 Growthing TUI agent 的计划器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"goal\":\"\",\"facts\":[],\"risks\":[],\"candidate_tools\":[{{\"name\":\"\",\"kind\":\"load_project_context|list_analysis_history|run_template_analysis|export_markdown_draft\",\"args_json\":\"{{}}\"}}]}}\n\n",
            "CLASSIFICATION:\n{classification:?}\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "CONTEXT:\n{context:?}\n"
        ),
        classification = classification,
        user_message = request.user_message,
        context = request.context
    )
}

pub fn build_agent_critique_prompt(
    request: &app_core::AgentTurnRequest,
    classification: &AgentClassification,
    plan: &AgentPlan,
) -> String {
    format!(
        concat!(
            "你是 Growthing TUI agent 的审查器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"risk_level\":\"low|medium|high\",\"issues\":[]}}\n\n",
            "CLASSIFICATION:\n{classification:?}\n\n",
            "PLAN:\n{plan:?}\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "CONTEXT:\n{context:?}\n"
        ),
        classification = classification,
        plan = plan,
        user_message = request.user_message,
        context = request.context
    )
}

pub fn build_agent_correction_prompt(
    request: &app_core::AgentTurnRequest,
    classification: &AgentClassification,
    plan: &AgentPlan,
    critique: &AgentCritique,
) -> String {
    format!(
        concat!(
            "你是 Growthing TUI agent 的纠偏器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"corrections\":[],\"revised_plan\":null,\"user_visible_question\":null}}\n\n",
            "CLASSIFICATION:\n{classification:?}\n\n",
            "PLAN:\n{plan:?}\n\n",
            "CRITIQUE:\n{critique:?}\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "CONTEXT:\n{context:?}\n"
        ),
        classification = classification,
        plan = plan,
        critique = critique,
        user_message = request.user_message,
        context = request.context
    )
}

pub fn build_agent_response_prompt(
    request: &app_core::AgentTurnRequest,
    classification: &AgentClassification,
    plan: &AgentPlan,
) -> String {
    format!(
        concat!(
            "你是 Growthing TUI agent 的回复器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"summary\":\"\",\"facts\":[],\"assumptions\":[],\"warnings\":[],\"next_steps\":[]}}\n\n",
            "CLASSIFICATION:\n{classification:?}\n\n",
            "PLAN:\n{plan:?}\n\n",
            "USER_MESSAGE:\n{user_message}\n\n",
            "CONTEXT:\n{context:?}\n"
        ),
        classification = classification,
        plan = plan,
        user_message = request.user_message,
        context = request.context
    )
}

pub fn build_name_table_prompt(request: &LlmNameTableRequest) -> String {
    let fields = request
        .fields
        .iter()
        .map(|field| {
            format!(
                "{}:{}:{:?}",
                field.name, field.data_type, field.semantic_role
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let table_name = request.table_name.as_deref().unwrap_or("(unknown)");
    let context = request.context.as_deref().unwrap_or("");
    format!(
        concat!(
            "你是 Growthing 的表命名器。只输出 JSON，不要解释。\n",
            "JSON schema:\n",
            "{{\"table_name\":\"\",\"rationale\":\"\",\"alternatives\":[]}}\n\n",
            "TABLE_NAME:\n{table_name}\n\n",
            "CONTEXT:\n{context}\n\n",
            "FIELDS:\n{fields}\n"
        ),
        table_name = table_name,
        context = context,
        fields = fields
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_prompt_mentions_flat_protocol() {
        let prompt = build_llm_classification_prompt(&LlmClassifyRequest {
            user_message: "分析".to_owned(),
            project_id: None,
            context: "ctx".to_owned(),
        });
        assert!(prompt.contains("\"need_clarify\""));
        assert!(prompt.contains("扁平对象"));
    }

    #[test]
    fn slot_and_critique_prompts_are_short_protocols() {
        let slot = build_slot_fill_prompt(
            "最近 30 天新增用户按渠道看",
            "reduced",
            &["users".to_owned()],
            &["trend", "breakdown"],
        );
        assert!(slot.contains("missing 用英文逗号分隔"));

        let critique = build_critique_prompt("candidate", &["bad field".to_owned()]);
        assert!(critique.contains("\"risk\""));
        assert!(critique.contains("VALIDATION_ERRORS"));
    }
}
