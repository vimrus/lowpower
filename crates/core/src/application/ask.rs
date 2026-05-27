use crate::domain::{
    AnalysisId, AnalysisIntent, AnalysisPlan, AnalysisResultRow, AnalysisRun, AnalysisSql,
    AnalysisStatus, AnalysisWarning, AskAnswer, AskClarificationResult, AskContextItem,
    AskExecutionSuccess, AskHistoricalExplanation, AskResult, AskSqlValidationFailure,
    AskStructuredConclusion, AskTemplateExecution, ProjectId, ReducedSchema, Relationship,
    SemanticRoleKind, TableProfile, TemplateAnalysisKind, TemplateAnalysisPlan,
    TemplateAnalysisRequest, TimeGrain,
};
use crate::ports::{
    AnalyticsEngine, AppRepository, CoreError, CoreResult, LlmClassification, LlmClassifyRequest,
    LlmStreamEvent, LlmSummarizeRequest, SchemaRetriever, SmallModelIntentClient,
};
use crate::schema_retrieval::{build_reduced_schema, render_catalog_text, retrieve_top_k};
use crate::sql_first::{
    QueryFilterSource, SortDirection, SqlDraftRequest, SqlIntentReviewRequest, SqlQueryInspection,
    SqlQueryInspector, SqlRepairRequest, SqlValidationError,
};

pub struct AskService<R, L> {
    repository: R,
    llm: L,
    analytics: Option<Box<dyn AnalyticsEngine>>,
    schema_retriever: Option<Box<dyn SchemaRetriever>>,
}

impl<R, L> AskService<R, L>
where
    R: AppRepository,
    L: SmallModelIntentClient,
{
    pub fn new(repository: R, llm: L) -> Self {
        Self {
            repository,
            llm,
            analytics: None,
            schema_retriever: None,
        }
    }

    pub fn with_analytics<A>(repository: R, llm: L, analytics: A) -> Self
    where
        A: AnalyticsEngine + 'static,
    {
        Self {
            repository,
            llm,
            analytics: Some(Box::new(analytics)),
            schema_retriever: None,
        }
    }

    pub fn with_retriever(mut self, retriever: Box<dyn SchemaRetriever>) -> Self {
        self.schema_retriever = Some(retriever);
        self
    }

    fn reduce_catalog_for_question(
        &self,
        project_id: ProjectId,
        question: &str,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> Option<ReducedSchema> {
        let retriever = self.schema_retriever.as_ref()?;
        let stored = self.repository.list_schema_embeddings(project_id).ok()?;
        if stored.is_empty() {
            return None;
        }
        let question_vec = retriever.embed_text(question).ok()?;
        let top_indices = retrieve_top_k(&question_vec, &stored, 10);
        Some(build_reduced_schema(
            &top_indices,
            &stored,
            catalog,
            relationships,
        ))
    }

    pub fn ask_project_question(
        &mut self,
        project_id: ProjectId,
        question: String,
    ) -> CoreResult<AskResult> {
        let mut sink = |_event: LlmStreamEvent| {};
        self.ask_project_question_stream(project_id, question, &mut sink)
    }

    pub fn ask_project_question_stream(
        &mut self,
        project_id: ProjectId,
        question: String,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<AskResult> {
        let catalog = self.repository.list_table_profiles(project_id)?;
        if catalog.is_empty() {
            return Err(CoreError::InvalidInput(
                "no table profiles available for the current project".to_owned(),
            ));
        }
        let relationships = self.repository.list_relationships(project_id)?;

        let reduced =
            self.reduce_catalog_for_question(project_id, &question, &catalog, &relationships);

        let classification = self.classify_question(project_id, &question)?;
        if classification.kind == "project_status" {
            return Ok(self.answer_project_status_question(project_id, question, &catalog));
        }
        if classification.kind == "catalog_request"
            && self.is_catalog_request_question(&question)
        {
            return Ok(self.answer_catalog_question(question, &catalog));
        }
        let history = self.build_context(project_id)?;
        if self.is_historical_explanation(&question, &history) {
            return self.fallback_to_history(project_id, question, events);
        }
        let sql_rules = sql_rules();
        let mut intent_events = |_event: LlmStreamEvent| {};
        let draft = self.llm.generate_sql_draft(
            SqlDraftRequest {
                question: question.clone(),
                catalog: reduced
                    .as_ref()
                    .map(|r| r.catalog.clone())
                    .unwrap_or_else(|| catalog.clone()),
                relationships: reduced
                    .as_ref()
                    .map(|r| r.relationships.clone())
                    .unwrap_or_else(|| relationships.clone()),
                rules: sql_rules.clone(),
                format_round: 1,
            },
            &mut intent_events,
        )?;
        let mut current_sql = draft.sql;
        let inspection = match self.inspect_sql(&current_sql, &catalog, &relationships) {
            Ok(inspection) => inspection,
            Err(errors) => {
                let repaired = self.repair_sql(
                    &question,
                    &current_sql,
                    &errors,
                    &catalog,
                    &relationships,
                    events,
                )?;
                current_sql = repaired;
                match self.inspect_sql(&current_sql, &catalog, &relationships) {
                    Ok(inspection) => inspection,
                    Err(errors) => {
                        return Ok(AskResult::SqlValidationFailure(
                            self.build_sql_validation_failure(question, Some(current_sql), errors),
                        ));
                    }
                }
            }
        };
        let normalized_steps = normalized_steps_from_inspection(&inspection);
        let verification = self.llm.verify_query_intent(
            SqlIntentReviewRequest {
                question: question.clone(),
                catalog: reduced
                    .as_ref()
                    .map(|r| r.catalog.clone())
                    .unwrap_or_else(|| catalog.clone()),
                relationships: reduced
                    .as_ref()
                    .map(|r| r.relationships.clone())
                    .unwrap_or_else(|| relationships.clone()),
                normalized_plan: inspection.plan.clone(),
                sql: Some(current_sql.clone()),
                format_round: 1,
            },
            events,
        )?;
        if verification.needs_clarification {
            return Ok(AskResult::Clarification(AskClarificationResult {
                question,
                reasons: vec![verification.reason],
                clarifying_question: verification.question,
            }));
        }
        if verification.needs_clarification {
            return Ok(AskResult::Clarification(AskClarificationResult {
                question,
                reasons: vec![verification.reason],
                clarifying_question: verification.question,
            }));
        }
        if !verification.intent_match {
            return Ok(AskResult::SqlValidationFailure(AskSqlValidationFailure {
                question,
                sql: Some(current_sql),
                reasons: vec![verification.reason],
            }));
        }
        let analytics = self.analytics.as_ref().ok_or_else(|| {
            CoreError::InvalidInput("analytics is required for ask execution".to_owned())
        })?;
        analytics.validate_readonly_sql(&current_sql)?;
        let query = analytics.execute_readonly_sql(&current_sql)?;
        let rows = super::query_result_to_rows(AnalysisId::new(), query);
        let mut facts = vec![format!("row_count={}", rows.len())];
        let summary = if rows.is_empty() {
            "已执行查询，但未返回结果。".to_owned()
        } else {
            // Include actual result rows as facts
            for row in rows.iter().take(5) {
                facts.push(format!("result={}", row.row_json));
            }
            if rows.len() > 5 {
                facts.push(format!("... and {} more rows", rows.len() - 5));
            }
            format!("已执行查询，返回 {} 行结果。", rows.len())
        };
        let answer =
            super::renderer::render_structured_answer(&super::renderer::StructuredAnswer {
                summary,
                facts,
                assumptions: vec![],
                warnings: inspection.warnings.clone(),
                next_steps: vec![],
            });
        let conclusion = AskStructuredConclusion {
            answer_type: "analysis_summary".to_owned(),
            facts: vec![format!("row_count={}", rows.len())],
            interpretations: vec![format!("query_steps={}", normalized_steps.join(" | "))],
            hypotheses: vec![],
            next_steps: vec![],
            warnings: inspection.warnings.clone(),
        };
        Ok(AskResult::ExecutionSuccess(AskExecutionSuccess {
            question,
            sql: current_sql,
            answer: AskAnswer {
                answer_text: answer,
                conclusion_json: serde_json::to_string(&conclusion)
                    .unwrap_or_else(|_| "{}".to_owned()),
            },
            conclusion,
        }))
    }

    pub fn answer_project_question_stream(
        &mut self,
        project_id: ProjectId,
        question: String,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<AskAnswer> {
        match self.ask_project_question_stream(project_id, question, events)? {
            AskResult::Clarification(outcome) => Ok(AskAnswer {
                answer_text: outcome.clarifying_question.clone(),
                conclusion_json: serde_json::json!({
                    "answer_type": "clarification",
                    "question": outcome.question,
                    "reasons": outcome.reasons,
                    "clarifying_question": outcome.clarifying_question,
                })
                .to_string(),
            }),
            AskResult::SqlValidationFailure(outcome) => Ok(AskAnswer {
                answer_text: outcome.reasons.join("；"),
                conclusion_json: serde_json::json!({
                    "answer_type": "sql_validation_failure",
                    "question": outcome.question,
                    "sql": outcome.sql,
                    "reasons": outcome.reasons,
                })
                .to_string(),
            }),
            AskResult::ExecutionSuccess(outcome) => Ok(outcome.answer),
            AskResult::HistoricalExplanation(outcome) => Ok(outcome.answer),
        }
    }

    fn fallback_to_history(
        &self,
        project_id: ProjectId,
        question: String,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<AskResult> {
        let context = self.build_context(project_id)?;
        if context.is_empty() {
            return Err(CoreError::InvalidInput(
                "no analysis history available for the current project".to_owned(),
            ));
        }

        let response = self.llm.summarize(
            LlmSummarizeRequest {
                question: question.clone(),
                context: render_ask_context(&context),
            },
            events,
        )?;

        let answer_text = super::renderer::render_summary(&response);
        Ok(AskResult::HistoricalExplanation(AskHistoricalExplanation {
            question,
            reason: "answered from historical analysis".to_owned(),
            answer: AskAnswer {
                answer_text,
                conclusion_json: response.conclusion_json,
            },
        }))
    }

    fn answer_catalog_question(&self, question: String, catalog: &[TableProfile]) -> AskResult {
        let table_names = catalog
            .iter()
            .map(|table| table.table_name.clone())
            .collect::<Vec<_>>();
        let facts = catalog
            .iter()
            .map(|table| {
                format!(
                    "table={} rows={} columns={}",
                    table.table_name,
                    table
                        .estimated_rows
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "unknown".to_owned()),
                    table.fields.len()
                )
            })
            .collect::<Vec<_>>();
        let summary = if question.contains("字段") || question.contains("结构") {
            catalog
                .iter()
                .map(|table| {
                    let fields = table
                        .fields
                        .iter()
                        .map(|field| format!("{}:{}", field.name, field.data_type))
                        .collect::<Vec<_>>()
                        .join("，");
                    format!("表 `{}` 的字段有：{}", table.table_name, fields)
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            format!(
                "当前项目共有 {} 张表：{}",
                table_names.len(),
                table_names.join("、")
            )
        };
        AskResult::HistoricalExplanation(AskHistoricalExplanation {
            question,
            reason: "answered directly from project table profiles".to_owned(),
            answer: AskAnswer {
                answer_text: summary.clone(),
                conclusion_json: serde_json::json!({
                    "answer_type": "project_catalog",
                    "summary": summary,
                    "facts": facts,
                    "assumptions": [],
                    "warnings": [],
                    "next_steps": []
                })
                .to_string(),
            },
        })
    }

    fn classify_question(
        &self,
        project_id: ProjectId,
        question: &str,
    ) -> CoreResult<LlmClassification> {
        let catalog = self.repository.list_table_profiles(project_id)?;
        let relationships = self.repository.list_relationships(project_id)?;
        let mut context = format!("project_id={}\n", project_id);
        context.push_str(&render_catalog_text(&catalog, &relationships));
        let mut sink = |_event: LlmStreamEvent| {};
        self.llm.classify(
            LlmClassifyRequest {
                user_message: question.to_owned(),
                project_id: Some(project_id),
                context,
            },
            &mut sink,
        )
    }

    fn is_historical_explanation(&self, question: &str, history: &[AskContextItem]) -> bool {
        if history.is_empty() {
            return false;
        }
        let lower = question.to_ascii_lowercase();
        lower.contains("why")
            || lower.contains("history")
            || lower.contains("previous")
            || lower.contains("before")
            || lower.contains("为什么")
            || lower.contains("历史")
            || lower.contains("上次")
            || lower.contains("之前")
    }

    fn is_catalog_request_question(&self, question: &str) -> bool {
        let lower = question.to_ascii_lowercase();
        let explicit_catalog_phrases = [
            "多少张表",
            "哪些表",
            "有什么表",
            "表清单",
            "表列表",
            "字段",
            "列",
            "结构",
            "schema",
            "catalog",
        ];
        explicit_catalog_phrases
            .iter()
            .any(|phrase| question.contains(phrase) || lower.contains(phrase))
    }

    fn inspect_sql(
        &self,
        sql: &str,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> Result<SqlQueryInspection, Vec<SqlValidationError>> {
        SqlQueryInspector::inspect(sql, catalog, relationships)
    }

    fn repair_sql(
        &self,
        question: &str,
        previous_sql: &str,
        errors: &[SqlValidationError],
        catalog: &[TableProfile],
        relationships: &[Relationship],
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<String> {
        let response = self.llm.repair_sql_draft(
            SqlRepairRequest {
                question: question.to_owned(),
                previous_sql: previous_sql.to_owned(),
                errors: errors.to_vec(),
                catalog: catalog.to_vec(),
                relationships: relationships.to_vec(),
                rules: sql_rules(),
                format_round: 1,
            },
            events,
        )?;
        Ok(response.sql)
    }

    fn build_sql_validation_failure(
        &self,
        question: String,
        sql: Option<String>,
        errors: Vec<SqlValidationError>,
    ) -> AskSqlValidationFailure {
        AskSqlValidationFailure {
            question,
            sql,
            reasons: errors.into_iter().map(|error| error.message).collect(),
        }
    }

    fn answer_project_status_question(
        &self,
        project_id: ProjectId,
        question: String,
        catalog: &[TableProfile],
    ) -> AskResult {
        let status = self
            .repository
            .get_project(project_id)
            .ok()
            .flatten()
            .map(|project| format!("{:?}", project.status))
            .unwrap_or_else(|| "unknown".to_owned());
        AskResult::HistoricalExplanation(AskHistoricalExplanation {
            question,
            reason: "answered directly from project status".to_owned(),
            answer: AskAnswer {
                answer_text: format!("项目状态是 {}，当前已登记 {} 张表。", status, catalog.len()),
                conclusion_json: serde_json::json!({
                    "answer_type": "project_status",
                    "status": status,
                    "table_count": catalog.len(),
                    "warnings": [],
                    "next_steps": []
                })
                .to_string(),
            },
        })
    }

    #[allow(dead_code)]
    fn build_auto_template_request(
        &self,
        project_id: ProjectId,
        plan: &AnalysisPlan,
        catalog: &[TableProfile],
    ) -> CoreResult<Option<TemplateAnalysisRequest>> {
        let Some(table) = select_template_table(plan, catalog) else {
            return Ok(None);
        };
        let table_catalog = std::slice::from_ref(table);
        let table_name = table.table_name.clone();

        let request = match plan.intent {
            AnalysisIntent::Trend => {
                let time_column = infer_time_column(table_catalog)
                    .or_else(|| plan.analysis_spec.join_path.first().cloned());
                let metric_key = plan
                    .analysis_spec
                    .metric
                    .clone()
                    .or_else(|| infer_metric_key(table_catalog));
                let Some(time_column) = time_column else {
                    return Ok(None);
                };
                let Some(metric_key) = metric_key else {
                    return Ok(None);
                };
                Some(TemplateAnalysisRequest {
                    project_id,
                    session_id: None,
                    analysis_kind: TemplateAnalysisKind::Trend,
                    table_name: Some(table_name),
                    metric_key: Some(metric_key),
                    dimension_key: plan.analysis_spec.dimensions.first().cloned(),
                    subject_id_column: None,
                    time_column: Some(time_column),
                    behavior_column: None,
                    funnel_steps: Vec::new(),
                    cohort_value: None,
                    return_value: None,
                    retention_days: None,
                    max_window_days: None,
                    grain: Some(TimeGrain::Day),
                    limit: Some(20),
                })
            }
            AnalysisIntent::Breakdown => {
                let dimension_key = plan.analysis_spec.dimensions.first().cloned();
                let metric_key = plan
                    .analysis_spec
                    .metric
                    .clone()
                    .or_else(|| infer_metric_key(table_catalog));
                let Some(dimension_key) = dimension_key else {
                    return Ok(None);
                };
                let Some(metric_key) = metric_key else {
                    return Ok(None);
                };
                Some(TemplateAnalysisRequest {
                    project_id,
                    session_id: None,
                    analysis_kind: TemplateAnalysisKind::Breakdown,
                    table_name: Some(table_name),
                    metric_key: Some(metric_key),
                    dimension_key: Some(dimension_key),
                    subject_id_column: None,
                    time_column: None,
                    behavior_column: None,
                    funnel_steps: Vec::new(),
                    cohort_value: None,
                    return_value: None,
                    retention_days: None,
                    max_window_days: None,
                    grain: None,
                    limit: Some(20),
                })
            }
            AnalysisIntent::Funnel => {
                return Ok(None);
            }
            AnalysisIntent::Retention => {
                return Ok(None);
            }
            AnalysisIntent::OpenQuestion => None,
        };

        Ok(request)
    }

    #[allow(dead_code)]
    fn execute_template_and_build_answer(
        &mut self,
        question: String,
        plan: AnalysisPlan,
        request: TemplateAnalysisRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<AskTemplateExecution> {
        let analytics = self.analytics.as_mut().ok_or_else(|| {
            CoreError::InvalidInput("analytics is required for template execution".to_owned())
        })?;
        let template_plan = validate_auto_template_request(request.clone())?;
        let sql = match template_plan.analysis_kind {
            TemplateAnalysisKind::Trend => super::build_trend_sql(&template_plan)?,
            TemplateAnalysisKind::Breakdown => super::build_breakdown_sql(&template_plan)?,
            TemplateAnalysisKind::Funnel => {
                return Err(CoreError::InvalidInput(
                    "automatic funnel execution is not enabled".to_owned(),
                ));
            }
            TemplateAnalysisKind::Retention => {
                return Err(CoreError::InvalidInput(
                    "automatic retention execution is not enabled".to_owned(),
                ));
            }
        };
        let analysis_id = AnalysisId::new();
        let sql_record = AnalysisSql {
            analysis_id,
            sql: sql.clone(),
        };
        let query = analytics.execute_readonly_sql(&sql)?;
        let rows = super::query_result_to_rows(analysis_id, query);
        let warnings = template_plan
            .warnings
            .iter()
            .cloned()
            .map(|warning| AnalysisWarning {
                analysis_id,
                warning,
            })
            .collect::<Vec<_>>();
        let run = AnalysisRun {
            id: analysis_id,
            project_id: request.project_id,
            session_id: request.session_id,
            analysis_type: template_plan.analysis_kind.clone(),
            question: Some(question.clone()),
            status: AnalysisStatus::Completed,
            plan_json: serialize_plan_json(&template_plan),
            result_summary_json: Some(format!(
                "{{\"row_count\":{},\"column_count\":{}}}",
                rows.len(),
                rows.first()
                    .map(|row| super::count_json_fields(&row.row_json))
                    .unwrap_or(0)
            )),
            created_at: None,
        };
        self.repository
            .save_analysis_run(&run, Some(&sql_record), &rows, &warnings)?;
        let summary = self.llm.summarize(
            LlmSummarizeRequest {
                question: question.clone(),
                context: render_ask_template_execution_context(&plan, &template_plan, &run, &rows),
            },
            events,
        )?;
        let rendered_summary = super::renderer::render_summary(&summary);
        let answer_text = format!(
            "{} 分析\n\n{}",
            template_plan.analysis_kind, rendered_summary
        );
        let conclusion_json = format!(
            "{{\"answer_type\":\"template_execution\",\"summary\":{},\"model_conclusion\":{}}}",
            super::json_string(Some(rendered_summary.as_str())),
            summary.conclusion_json
        );
        Ok(AskTemplateExecution {
            question,
            answer: AskAnswer {
                answer_text,
                conclusion_json,
            },
            plan,
            template_plan,
            analysis_run: run,
            sql,
        })
    }

    fn build_context(&self, project_id: ProjectId) -> CoreResult<Vec<AskContextItem>> {
        let mut items = Vec::new();
        for run in self.repository.list_analysis_runs(project_id)? {
            let sql = self.repository.get_analysis_sql(run.id)?.map(|sql| sql.sql);
            let warnings = self
                .repository
                .list_analysis_warnings(run.id)?
                .into_iter()
                .map(|warning| warning.warning)
                .collect::<Vec<_>>();
            let result_rows = self
                .repository
                .list_analysis_results(run.id)?
                .into_iter()
                .map(|row| row.row_json)
                .collect::<Vec<_>>();
            items.push(AskContextItem {
                analysis_id: run.id,
                analysis_type: run.analysis_type,
                plan_json: run.plan_json,
                sql,
                result_rows,
                result_summary_json: run.result_summary_json,
                warnings,
            });
        }
        Ok(items)
    }
}

#[allow(dead_code)]
fn select_template_table<'a>(
    plan: &AnalysisPlan,
    catalog: &'a [TableProfile],
) -> Option<&'a TableProfile> {
    let referenced_fields = referenced_plan_fields(plan);
    if referenced_fields.is_empty() {
        return catalog.first();
    }

    catalog
        .iter()
        .find(|table| {
            referenced_fields
                .iter()
                .all(|field| table.fields.iter().any(|profile| profile.name == *field))
        })
        .or_else(|| catalog.first())
}

fn sql_rules() -> Vec<String> {
    vec![
        "only read-only select queries are allowed".to_owned(),
        "single statement only".to_owned(),
        "use confirmed relationships only".to_owned(),
        "avoid windows, unions, and nested subqueries".to_owned(),
    ]
}

fn normalized_steps_from_inspection(inspection: &SqlQueryInspection) -> Vec<String> {
    let mut steps = Vec::new();
    for scan in &inspection.plan.scans {
        steps.push(format!("scan {}", scan.table));
    }
    for join in &inspection.plan.joins {
        steps.push(format!(
            "join {} on {}",
            join.table,
            join.conditions.join(" and ")
        ));
    }
    for filter in &inspection.plan.filters {
        let source = match filter.source {
            QueryFilterSource::Where => "filter",
            QueryFilterSource::Having => "having",
        };
        steps.push(format!("{source} {}", filter.expression));
    }
    for grouping in &inspection.plan.groupings {
        steps.push(format!("group by {}", grouping.expression));
    }
    for aggregation in &inspection.plan.aggregations {
        steps.push(format!("{}({})", aggregation.function, aggregation.target));
    }
    for ordering in &inspection.plan.orderings {
        let direction = match ordering.direction {
            SortDirection::Asc => "asc",
            SortDirection::Desc => "desc",
        };
        steps.push(format!("order by {} {}", ordering.expression, direction));
    }
    if let Some(limit) = inspection.plan.limit {
        steps.push(format!("limit {limit}"));
    }
    steps
}

#[allow(dead_code)]
fn referenced_plan_fields(plan: &AnalysisPlan) -> Vec<&str> {
    let mut fields = Vec::new();
    if let Some(metric) = plan.analysis_spec.metric.as_deref() {
        fields.push(metric);
    }
    fields.extend(plan.analysis_spec.dimensions.iter().map(String::as_str));
    fields.extend(plan.analysis_spec.join_path.iter().map(String::as_str));
    fields
}

#[allow(dead_code)]
fn infer_time_column(catalog: &[TableProfile]) -> Option<String> {
    catalog
        .iter()
        .flat_map(|table| table.fields.iter())
        .find(|field| field.semantic_role == Some(SemanticRoleKind::Time))
        .map(|field| field.name.clone())
}

#[allow(dead_code)]
fn infer_metric_key(catalog: &[TableProfile]) -> Option<String> {
    catalog
        .iter()
        .flat_map(|table| table.fields.iter())
        .find(|field| field.semantic_role == Some(SemanticRoleKind::NumericMeasure))
        .map(|field| field.name.clone())
}

#[allow(dead_code)]
fn validate_auto_template_request(
    request: TemplateAnalysisRequest,
) -> CoreResult<TemplateAnalysisPlan> {
    let template = request.analysis_kind;
    let mut plan = TemplateAnalysisPlan {
        analysis_kind: template.clone(),
        table_name: request.table_name,
        metric_key: request.metric_key,
        dimension_key: request.dimension_key,
        subject_id_column: request.subject_id_column,
        time_column: request.time_column,
        behavior_column: request.behavior_column,
        funnel_steps: request.funnel_steps,
        cohort_value: request.cohort_value,
        return_value: request.return_value,
        retention_days: request.retention_days,
        max_window_days: request.max_window_days,
        grain: request.grain,
        limit: request.limit,
        warnings: vec![],
        sql: None,
    };

    match template {
        TemplateAnalysisKind::Trend => {
            plan.table_name
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
            plan.time_column
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("time column is required".to_owned()))?;
            plan.metric_key
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("metric key is required".to_owned()))?;
            plan.grain
                .ok_or_else(|| CoreError::InvalidInput("time grain is required".to_owned()))?;
            plan.warnings
                .push("trend sql is deterministic and read-only".to_owned());
            Ok(plan)
        }
        TemplateAnalysisKind::Breakdown => {
            plan.table_name
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
            plan.dimension_key
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("dimension key is required".to_owned()))?;
            plan.metric_key
                .as_ref()
                .ok_or_else(|| CoreError::InvalidInput("metric key is required".to_owned()))?;
            plan.warnings
                .push("breakdown sql is deterministic and read-only".to_owned());
            Ok(plan)
        }
        TemplateAnalysisKind::Funnel | TemplateAnalysisKind::Retention => {
            Err(CoreError::InvalidInput(
                "automatic funnel/retention execution is not enabled".to_owned(),
            ))
        }
    }
}

#[allow(dead_code)]
fn serialize_plan_json(plan: &TemplateAnalysisPlan) -> String {
    let mut fields = vec![
        format!("\"analysis_kind\":\"{}\"", plan.analysis_kind),
        format!(
            "\"table_name\":{}",
            super::json_string(plan.table_name.as_deref())
        ),
        format!(
            "\"metric_key\":{}",
            super::json_string(plan.metric_key.as_deref())
        ),
        format!(
            "\"dimension_key\":{}",
            super::json_string(plan.dimension_key.as_deref())
        ),
        format!(
            "\"subject_id_column\":{}",
            super::json_string(plan.subject_id_column.as_deref())
        ),
        format!(
            "\"time_column\":{}",
            super::json_string(plan.time_column.as_deref())
        ),
        format!(
            "\"grain\":{}",
            plan.grain
                .map(|grain| format!("\"{grain}\""))
                .unwrap_or_else(|| "null".to_owned())
        ),
        format!(
            "\"limit\":{}",
            plan.limit
                .map(|limit| limit.to_string())
                .unwrap_or_else(|| "null".to_owned())
        ),
    ];
    if !plan.warnings.is_empty() {
        let warnings = plan
            .warnings
            .iter()
            .map(|warning| super::json_string(Some(warning.as_str())))
            .collect::<Vec<_>>()
            .join(",");
        fields.push(format!("\"warnings\":[{warnings}]"));
    } else {
        fields.push("\"warnings\":[]".to_owned());
    }
    fields.push(format!(
        "\"sql\":{}",
        super::json_string(plan.sql.as_deref())
    ));
    format!("{{{}}}", fields.join(","))
}

fn render_ask_context(items: &[AskContextItem]) -> String {
    let mut output = String::new();
    for item in items {
        output.push_str("analysis_id=");
        output.push_str(&item.analysis_id.to_string());
        output.push('\n');
        output.push_str("analysis_type=");
        output.push_str(&item.analysis_type.to_string());
        output.push('\n');
        output.push_str("plan=");
        output.push_str(&item.plan_json);
        output.push('\n');
        if let Some(sql) = &item.sql {
            output.push_str("sql=");
            output.push_str(sql);
            output.push('\n');
        }
        if let Some(summary) = &item.result_summary_json {
            output.push_str("result_summary=");
            output.push_str(summary);
            output.push('\n');
        }
        if !item.result_rows.is_empty() {
            output.push_str("result_rows=");
            output.push_str(&item.result_rows.join(" || "));
            output.push('\n');
        }
        if !item.warnings.is_empty() {
            output.push_str("warnings=");
            output.push_str(&item.warnings.join(" | "));
            output.push('\n');
        }
        output.push('\n');
    }
    output
}

#[allow(dead_code)]
fn render_ask_template_execution_context(
    plan: &AnalysisPlan,
    template_plan: &TemplateAnalysisPlan,
    run: &AnalysisRun,
    rows: &[AnalysisResultRow],
) -> String {
    let mut output = String::new();
    output.push_str("analysis_id=");
    output.push_str(&run.id.to_string());
    output.push('\n');
    output.push_str("analysis_kind=");
    output.push_str(&template_plan.analysis_kind.to_string());
    output.push('\n');
    output.push_str("intent=");
    output.push_str(&plan.intent.to_string());
    output.push('\n');
    output.push_str("question=");
    output.push_str(&plan.question);
    output.push('\n');
    output.push_str("row_count=");
    output.push_str(&rows.len().to_string());
    output.push('\n');
    output.push_str("sql=");
    output.push_str(template_plan.sql.as_deref().unwrap_or(""));
    output.push('\n');
    if let Some(summary) = &run.result_summary_json {
        output.push_str("result_summary=");
        output.push_str(summary);
        output.push('\n');
    }
    if !template_plan.warnings.is_empty() {
        output.push_str("warnings=");
        output.push_str(&template_plan.warnings.join(" | "));
        output.push('\n');
    }
    if !rows.is_empty() {
        output.push_str("result_rows=");
        output.push_str(
            &rows
                .iter()
                .map(|row| row.row_json.as_str())
                .collect::<Vec<_>>()
                .join(" || "),
        );
        output.push('\n');
    }
    output
}
