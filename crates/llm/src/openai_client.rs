use std::sync::Arc;

use app_core::{
    CoreError, CoreResult, LlmClassification, LlmClassifyRequest, LlmClient, LlmNameTableRequest,
    LlmNameTableResponse, LlmPlanRequest, LlmPlanResponse, LlmRepairRequest, LlmRepairResponse,
    LlmStreamEvent, LlmSummarizeRequest, LlmSummary, SmallModelIntentCandidateRequest,
    SmallModelIntentCandidateResponse, SmallModelIntentClient,
};
use async_openai::Client;
use async_openai::config::OpenAIConfig;
use async_openai::types::chat::{
    ChatCompletionRequestMessage, ChatCompletionRequestUserMessageArgs,
    CreateChatCompletionRequestArgs,
};

use crate::protocol_decoder;
use crate::repair;
use crate::small_model_prompt;
use crate::sql_first;

#[derive(Debug, Clone)]
pub struct OpenAiChatClient {
    client: Arc<Client<OpenAIConfig>>,
    model_name: Arc<str>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl OpenAiChatClient {
    pub fn new(api_url: &str, api_key: &str, model_name: &str) -> CoreResult<Self> {
        let config = OpenAIConfig::default()
            .with_api_base(api_url)
            .with_api_key(api_key);
        let client = Client::with_config(config);
        let runtime = tokio::runtime::Runtime::new()
            .map_err(|error| CoreError::Llm(format!("failed to create tokio runtime: {error}")))?;
        Ok(Self {
            client: Arc::new(client),
            model_name: Arc::from(model_name),
            runtime: Arc::new(runtime),
        })
    }

    fn chat(&self, prompt: &str, events: &mut dyn FnMut(LlmStreamEvent)) -> CoreResult<String> {
        let system = "只输出 JSON，不要输出额外解释。";

        let messages = vec![
            ChatCompletionRequestMessage::System(
                async_openai::types::chat::ChatCompletionRequestSystemMessageArgs::default()
                    .content(system)
                    .build()
                    .map_err(|e| CoreError::Llm(format!("build system message: {e}")))?,
            ),
            ChatCompletionRequestMessage::User(
                ChatCompletionRequestUserMessageArgs::default()
                    .content(prompt)
                    .build()
                    .map_err(|e| CoreError::Llm(format!("build user message: {e}")))?,
            ),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(self.model_name.as_ref())
            .messages(messages)
            .max_completion_tokens(512u32)
            .build()
            .map_err(|e| CoreError::Llm(format!("build chat request: {e}")))?;

        events(LlmStreamEvent::Status("calling API".to_owned()));

        let client = self.client.clone();
        let response = self
            .runtime
            .block_on(async move { client.chat().create(request).await })
            .map_err(|error| CoreError::Llm(format!("API error: {error}")))?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|choice| choice.message.content)
            .unwrap_or_default();

        events(LlmStreamEvent::Status(format!(
            "--- RAW OUTPUT ---\n{content}\n--- END RAW OUTPUT ---"
        )));
        Ok(content)
    }

    fn generate_sql_draft_inner(
        &self,
        request: crate::sql_first::SqlDraftRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
        let prompt = self.build_sql_draft_prompt(&request);
        let generated = self.chat(&prompt, events)?;
        let sql = sql_first::parse_sql_output(&generated)?;
        Ok(crate::sql_first::SqlDraftResponse { sql })
    }

    fn repair_sql_draft_inner(
        &self,
        request: crate::sql_first::SqlRepairDraftRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<crate::sql_first::SqlRepairDraftResponse> {
        let prompt = self.build_sql_repair_prompt(&request);
        let generated = self.chat(&prompt, events)?;
        let sql = sql_first::parse_sql_output(&generated)?;
        Ok(crate::sql_first::SqlRepairDraftResponse { sql })
    }

    fn verify_query_intent_inner(
        &self,
        request: crate::sql_first::QueryIntentVerificationRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<crate::sql_first::QueryIntentVerificationResponse> {
        let prompt = self.build_query_intent_verification_prompt(&request);
        let generated = self.chat(&prompt, events)?;
        sql_first::parse_query_intent_verification_output(&generated)
    }

    fn build_sql_draft_prompt(&self, request: &crate::sql_first::SqlDraftRequest) -> String {
        sql_first::build_sql_draft_prompt(request)
    }

    fn build_sql_repair_prompt(&self, request: &crate::sql_first::SqlRepairDraftRequest) -> String {
        sql_first::build_sql_repair_prompt(request)
    }

    fn build_query_intent_verification_prompt(
        &self,
        request: &crate::sql_first::QueryIntentVerificationRequest,
    ) -> String {
        sql_first::build_query_intent_verification_prompt(request)
    }

    fn build_classify_prompt(&self, request: &LlmClassifyRequest) -> String {
        format!(
            "你是 Growthing 的安全分类器。只输出 JSON，不要解释。\n\
             JSON schema:\n\
             {{\"kind\":\"analysis|clarification_reply|report_request|project_status|catalog_request|unsupported\",\"notes\":[]}}\n\
             catalog_request 只用于明确在问表清单、表结构、字段列表这类目录问题。\n\n\
             USER_MESSAGE:\n{user_message}\n\n\
             PROJECT_ID:\n{project_id:?}\n\n\
             CONTEXT:\n{context}\n",
            user_message = request.user_message,
            project_id = request.project_id,
            context = request.context
        )
    }
}

impl LlmClient for OpenAiChatClient {
    fn classify(
        &self,
        request: LlmClassifyRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmClassification> {
        let prompt = self.build_classify_prompt(&request);
        let generated = self.chat(&prompt, events)?;
        let value = match protocol_decoder::parse_structured_output(&generated) {
            Ok(value) => value,
            Err(error) => {
                let repaired = self.repair(
                    LlmRepairRequest {
                        raw_output: generated,
                        schema: "{\"kind\":\"analysis|clarification_reply|report_request|project_status|catalog_request|unsupported\",\"notes\":[]}".to_owned(),
                        errors: vec![format!("{error}")],
                    },
                    events,
                )?;
                let repaired_str = repaired.payload;
                protocol_decoder::parse_structured_output(&repaired_str).map_err(|error| {
                    CoreError::Llm(format!("failed to parse repaired classification: {error}"))
                })?
            }
        };
        let kind = value
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unsupported")
            .to_owned();
        let notes = value
            .get("notes")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(LlmClassification { kind, notes })
    }

    fn plan(
        &self,
        _request: LlmPlanRequest,
        _events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmPlanResponse> {
        Err(CoreError::Llm(
            "plan not implemented for API client".to_owned(),
        ))
    }

    fn summarize(
        &self,
        _request: LlmSummarizeRequest,
        _events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmSummary> {
        Err(CoreError::Llm(
            "summarize not implemented for API client".to_owned(),
        ))
    }

    fn name_table(
        &self,
        request: LlmNameTableRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmNameTableResponse> {
        let fields_str: Vec<String> = request
            .fields
            .iter()
            .map(|f| format!("{}:{}:{:?}", f.name, f.data_type, f.semantic_role))
            .collect();
        let fields_text = if fields_str.is_empty() {
            "[]".to_owned()
        } else {
            fields_str.join("\n")
        };
        let table_name = request.table_name.as_deref().unwrap_or("(unknown)");
        let context = request.context.as_deref().unwrap_or("");
        let prompt = format!(
            "你是 Growthing 的表命名器。只输出 JSON，不要解释。\n\
             JSON schema:\n\
             {{\"table_name\":\"\",\"rationale\":\"\",\"alternatives\":[]}}\n\n\
             TABLE_NAME:\n{table_name}\n\n\
             CONTEXT:\n{context}\n\n\
             FIELDS:\n{fields_text}\n",
            table_name = table_name,
            context = context,
            fields_text = fields_text,
        );
        let generated = self.chat(&prompt, events)?;
        let value = protocol_decoder::parse_structured_output(&generated)
            .map_err(|error| CoreError::Llm(format!("name_table parse: {error}")))?;
        let table_name = value["table_name"]
            .as_str()
            .unwrap_or("imported_table")
            .to_owned();
        let rationale = value["rationale"].as_str().unwrap_or("").to_owned();
        let alternatives: Vec<String> = value["alternatives"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        Ok(LlmNameTableResponse {
            table_name,
            rationale,
            alternatives,
        })
    }

    fn repair(
        &self,
        request: LlmRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmRepairResponse> {
        let prompt = repair::build_repair_prompt(&repair::RepairRequest {
            raw_output: request.raw_output,
            schema: request.schema,
            errors: request.errors,
        });
        let generated = self.chat(&prompt, events)?;
        let response = repair::parse_repair_output(&generated)?;
        Ok(LlmRepairResponse {
            repaired: response.repaired,
            payload: response.payload,
        })
    }

    fn generate_sql_draft(
        &self,
        request: app_core::SqlDraftRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<app_core::SqlDraftResponse> {
        let minimal_catalog =
            app_core::render_catalog_text(&request.catalog, &request.relationships);
        let confirmed_relationships: Vec<String> = request
            .relationships
            .iter()
            .filter(|r| r.confirmed_by_user)
            .map(|r| {
                format!(
                    "{}.{} -> {}.{}",
                    r.left_table, r.left_column, r.right_table, r.right_column
                )
            })
            .collect();
        let inner = crate::sql_first::SqlDraftRequest {
            question: request.question,
            minimal_catalog,
            confirmed_relationships,
            sql_rules: request.rules,
        };
        let draft = self.generate_sql_draft_inner(inner, events)?;
        Ok(app_core::SqlDraftResponse { sql: draft.sql })
    }

    fn repair_sql_draft(
        &self,
        request: app_core::SqlRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<app_core::SqlRepairResponse> {
        let minimal_catalog =
            app_core::render_catalog_text(&request.catalog, &request.relationships);
        let confirmed_relationships: Vec<String> = request
            .relationships
            .iter()
            .filter(|r| r.confirmed_by_user)
            .map(|r| {
                format!(
                    "{}.{} -> {}.{}",
                    r.left_table, r.left_column, r.right_table, r.right_column
                )
            })
            .collect();
        let inner = crate::sql_first::SqlRepairDraftRequest {
            question: request.question,
            previous_sql: request.previous_sql,
            validation_errors: request.errors.into_iter().map(|e| e.message).collect(),
            minimal_catalog,
            confirmed_relationships,
            sql_rules: request.rules,
        };
        let repaired = self.repair_sql_draft_inner(inner, events)?;
        Ok(app_core::SqlRepairResponse {
            repaired: true,
            sql: repaired.sql,
        })
    }

    fn verify_query_intent(
        &self,
        request: app_core::SqlIntentReviewRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<app_core::SqlIntentReviewResponse> {
        let steps = request
            .normalized_plan
            .scans
            .iter()
            .map(|s| format!("scan {}", s.table))
            .chain(
                request
                    .normalized_plan
                    .aggregations
                    .iter()
                    .map(|a| format!("aggregate {}", a.function)),
            )
            .chain(
                request
                    .normalized_plan
                    .filters
                    .iter()
                    .map(|f| format!("filter {}", f.expression)),
            )
            .collect();
        let minimal_catalog_summary: Vec<String> = request
            .catalog
            .iter()
            .map(|t| t.table_name.clone())
            .collect();
        let inner = crate::sql_first::QueryIntentVerificationRequest {
            question: request.question,
            sql: request.sql,
            normalized_query_steps: steps,
            minimal_catalog_summary: minimal_catalog_summary.join("/"),
        };
        let verification = self.verify_query_intent_inner(inner, events)?;
        Ok(app_core::SqlIntentReviewResponse {
            intent_match: verification.match_intent,
            reason: verification.reason.unwrap_or_default(),
            needs_clarification: verification.needs_clarification,
            question: verification.clarification_question.unwrap_or_default(),
        })
    }
}

impl SmallModelIntentClient for OpenAiChatClient {
    fn candidate_intent(
        &self,
        request: SmallModelIntentCandidateRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentCandidateResponse> {
        let prompt = small_model_prompt::build_slot_fill_prompt(
            &request.question,
            &request.context,
            &[],
            &["trend", "breakdown", "funnel", "retention", "open_question"],
        );
        let generated = self.chat(&prompt, events)?;
        let value = protocol_decoder::parse_structured_output(&generated).map_err(|error| {
            CoreError::Llm(format!("failed to parse intent candidate: {error}"))
        })?;
        Ok(SmallModelIntentCandidateResponse {
            raw_output: serde_json::to_string(&value)
                .map_err(|error| CoreError::Llm(format!("serialize response: {error}")))?,
        })
    }
}

use app_core::agent::{
    AgentClassification, AgentCorrection, AgentCritique, AgentPlan, AgentPlanner,
    AgentPlannerError, AgentPlannerResult, AgentResponse,
};

#[derive(Debug, Clone)]
pub struct OpenAiAgentPlanner {
    client: OpenAiChatClient,
}

impl OpenAiAgentPlanner {
    pub fn new(client: OpenAiChatClient) -> Self {
        Self { client }
    }
}

impl AgentPlanner for OpenAiAgentPlanner {
    fn classify(
        &mut self,
        request: &app_core::AgentTurnRequest,
    ) -> AgentPlannerResult<AgentClassification> {
        let prompt = crate::small_model_prompt::build_agent_classification_prompt(request);
        let mut sink = |_event: LlmStreamEvent| {};
        let output = self
            .client
            .chat(&prompt, &mut sink)
            .map_err(|error| AgentPlannerError::Other(error.to_string()))?;
        parse_agent_classification(&output)
    }

    fn plan(
        &mut self,
        request: &app_core::AgentTurnRequest,
        classification: &AgentClassification,
    ) -> AgentPlannerResult<AgentPlan> {
        let prompt = crate::small_model_prompt::build_agent_plan_prompt(request, classification);
        let mut sink = |_event: LlmStreamEvent| {};
        let output = self
            .client
            .chat(&prompt, &mut sink)
            .map_err(|error| AgentPlannerError::Other(error.to_string()))?;
        parse_agent_plan(&output)
    }

    fn critique(
        &mut self,
        request: &app_core::AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentCritique> {
        let prompt =
            crate::small_model_prompt::build_agent_critique_prompt(request, classification, plan);
        let mut sink = |_event: LlmStreamEvent| {};
        let output = self
            .client
            .chat(&prompt, &mut sink)
            .map_err(|error| AgentPlannerError::Other(error.to_string()))?;
        parse_agent_critique(&output)
    }

    fn correct(
        &mut self,
        request: &app_core::AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
        critique: &AgentCritique,
    ) -> AgentPlannerResult<AgentCorrection> {
        let prompt = crate::small_model_prompt::build_agent_correction_prompt(
            request,
            classification,
            plan,
            critique,
        );
        let mut sink = |_event: LlmStreamEvent| {};
        let output = self
            .client
            .chat(&prompt, &mut sink)
            .map_err(|error| AgentPlannerError::Other(error.to_string()))?;
        parse_agent_correction(&output)
    }

    fn respond(
        &mut self,
        request: &app_core::AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentResponse> {
        let prompt =
            crate::small_model_prompt::build_agent_response_prompt(request, classification, plan);
        let mut sink = |_event: LlmStreamEvent| {};
        let output = self
            .client
            .chat(&prompt, &mut sink)
            .map_err(|error| AgentPlannerError::Other(error.to_string()))?;
        parse_agent_response(&output)
    }
}

fn parse_agent_classification(output: &str) -> AgentPlannerResult<AgentClassification> {
    let value = protocol_decoder::parse_structured_output(output)
        .map_err(|e| AgentPlannerError::JsonParse(format!("classification: {e}")))?;
    let kind = value["kind"]
        .as_str()
        .unwrap_or("unsupported")
        .parse()
        .map_err(AgentPlannerError::InvalidPlan)?;
    let notes = value["notes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentClassification { kind, notes })
}

fn parse_agent_plan(output: &str) -> AgentPlannerResult<AgentPlan> {
    let value = protocol_decoder::parse_structured_output(output)
        .map_err(|e| AgentPlannerError::JsonParse(format!("plan: {e}")))?;
    let goal = value["goal"].as_str().unwrap_or("").to_owned();
    let facts: Vec<String> = value["facts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let risks: Vec<String> = value["risks"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let candidate_tools: Vec<app_core::agent::AgentToolCall> = value["candidate_tools"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    let name = v["name"].as_str().unwrap_or("").to_owned();
                    let kind_str = v["kind"].as_str().unwrap_or("");
                    let kind = parse_agent_tool_kind(kind_str).ok()?;
                    let args_json = v["args_json"].as_str().unwrap_or("{}").to_owned();
                    Some(app_core::agent::AgentToolCall {
                        name,
                        kind,
                        args_json,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentPlan {
        goal,
        facts,
        risks,
        candidate_tools,
    })
}

fn parse_agent_critique(output: &str) -> AgentPlannerResult<AgentCritique> {
    let value = protocol_decoder::parse_structured_output(output)
        .map_err(|e| AgentPlannerError::JsonParse(format!("critique: {e}")))?;
    let risk_level = match value["risk_level"].as_str() {
        Some("high") | Some("High") => app_core::CorrectionRisk::High,
        Some("medium") | Some("Medium") => app_core::CorrectionRisk::Medium,
        _ => app_core::CorrectionRisk::Low,
    };
    let issues: Vec<String> = value["issues"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentCritique { risk_level, issues })
}

fn parse_agent_correction(output: &str) -> AgentPlannerResult<AgentCorrection> {
    let value = protocol_decoder::parse_structured_output(output)
        .map_err(|e| AgentPlannerError::JsonParse(format!("correction: {e}")))?;
    let corrections: Vec<String> = value["corrections"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let revised_plan = value["revised_plan"].as_object().map(|_| {
        // Re-parse the revised_plan as an AgentPlan
        serde_json::to_string(&value["revised_plan"])
            .ok()
            .and_then(|s| parse_agent_plan(&s).ok())
    });
    let user_visible_question = value["user_visible_question"].as_str().map(String::from);
    Ok(AgentCorrection {
        corrections,
        revised_plan: revised_plan.flatten(),
        user_visible_question,
    })
}

fn parse_agent_response(output: &str) -> AgentPlannerResult<AgentResponse> {
    let value = protocol_decoder::parse_structured_output(output)
        .map_err(|e| AgentPlannerError::JsonParse(format!("response: {e}")))?;
    let summary = value["summary"].as_str().unwrap_or("").to_owned();
    let facts: Vec<String> = value["facts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let assumptions: Vec<String> = value["assumptions"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let warnings: Vec<String> = value["warnings"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let next_steps: Vec<String> = value["next_steps"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentResponse {
        summary,
        facts,
        assumptions,
        warnings,
        next_steps,
    })
}

fn parse_agent_tool_kind(kind: &str) -> AgentPlannerResult<app_core::agent::AgentToolKind> {
    for segment in kind.split('|') {
        let segment = segment.trim();
        match segment {
            "load_project_context" | "LoadProjectContext" => {
                return Ok(app_core::agent::AgentToolKind::LoadProjectContext);
            }
            "list_analysis_history" | "ListAnalysisHistory" => {
                return Ok(app_core::agent::AgentToolKind::ListAnalysisHistory);
            }
            "ask_question" | "AskQuestion" => {
                return Ok(app_core::agent::AgentToolKind::AskQuestion);
            }
            "export_markdown_draft" | "ExportMarkdownDraft" => {
                return Ok(app_core::agent::AgentToolKind::ExportMarkdownDraft);
            }
            _ => continue,
        }
    }
    Err(AgentPlannerError::InvalidPlan(format!(
        "unknown tool kind: {kind}"
    )))
}
