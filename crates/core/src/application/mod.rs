#![allow(dead_code, unused_imports)]

mod ask;
mod project;
#[path = "../renderer.rs"]
mod renderer;

pub use ask::AskService;
pub use project::{
    CheckUpdatesRequest, ImportCsvRequest, ImportCsvResponse, ImportDirectoryRequest,
    ImportFileRequest, ProjectService, SyncDatabaseRequest,
};

use std::collections::HashMap;
use std::path::PathBuf;

use crate::domain::{
    AnalysisId, AnalysisPlan, AnalysisRun, AnalysisSql, AnalysisStatus, AnalysisWarning,
    AskContextItem, ModelConfig, Project, ProjectConfig, ProjectId, ProjectStatus, ReportFragment,
    TableProfile, TemplateAnalysisPlan,
};
use crate::domain::{
    JoinCardinality, JoinType, MissingSemanticRoleKind, Relationship, RelationshipId,
    RelationshipSuggestion, SemanticRoleKind, TemplateAnalysisKind, TemplateAnalysisRequest,
    TimeGrain,
};
use crate::join_path::{JoinPath, JoinPathResolver};
use crate::ports::{AnalyticsEngine, AppRepository, CoreError, CoreResult, QueryResult};
use crate::sql_first::{QueryFilterSource, SortDirection};

pub struct AppContext<R, A> {
    pub repository: R,
    pub analytics: A,
}

impl<R, A> AppContext<R, A> {
    pub fn new(repository: R, analytics: A) -> Self {
        Self {
            repository,
            analytics,
        }
    }
}

pub struct ProjectBootstrapper;

impl ProjectBootstrapper {
    pub fn build(name: impl Into<String>, root: impl Into<PathBuf>) -> Project {
        let root = root.into();
        let name = name.into();
        Project {
            id: ProjectId::new(),
            key: name.clone(),
            name,
            root: root.clone(),
            status: ProjectStatus::Active,
            deleted_at: None,
            config: ProjectConfig {
                model: ModelConfig::qwen_default(root.join("models").join("Qwen-0.8B.gguf")),
                ..ProjectConfig::default()
            },
        }
    }
}

pub struct SemanticService<R, A> {
    repository: R,
    analytics: A,
}

pub struct ReportService<R> {
    repository: R,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateAnalysisSqlPlan {
    pub plan: TemplateAnalysisPlan,
    pub sql: String,
    pub warnings: Vec<String>,
    pub metric_snapshot: Option<String>,
    pub dimension_snapshot: Option<String>,
}

pub struct RelationshipService<R> {
    repository: R,
}

impl<R> ReportService<R>
where
    R: AppRepository,
{
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn export_markdown(&self, project: &Project) -> CoreResult<String> {
        let fragments = self.report_fragments(project.id)?;
        Ok(render_report_markdown(&project.name, &fragments))
    }

    pub fn list_analysis_history(&self, project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
        self.repository.list_analysis_runs(project_id)
    }

    fn report_fragments(&self, project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
        let existing = self.repository.list_report_fragments(project_id)?;
        if !existing.is_empty() {
            return Ok(existing);
        }

        let mut fragments = Vec::new();
        for run in self.repository.list_analysis_runs(project_id)? {
            let Some(sql) = self.repository.get_analysis_sql(run.id)? else {
                continue;
            };
            let rows = self.repository.list_analysis_results(run.id)?;
            let warnings = self.repository.list_analysis_warnings(run.id)?;
            fragments.push(build_report_fragment_from_run(&run, &sql, &rows, &warnings));
        }

        Ok(fragments)
    }
}

impl<R> RelationshipService<R>
where
    R: AppRepository,
{
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn list_relationships(&self, project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
        self.repository.list_relationships(project_id)
    }

    pub fn confirm_relationship(
        &mut self,
        project_id: ProjectId,
        relationship: Relationship,
    ) -> CoreResult<()> {
        self.repository.save_relationship(project_id, &relationship)
    }

    pub fn suggest_relationships(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<RelationshipSuggestion>> {
        let catalog = self.repository.list_table_profiles(project_id)?;
        Ok(build_relationship_suggestions(&catalog))
    }

    pub fn resolve_join_path(
        &self,
        project_id: ProjectId,
        from_table: &str,
        to_table: &str,
    ) -> CoreResult<JoinPath> {
        let relationships = self.repository.list_relationships(project_id)?;
        JoinPathResolver::resolve(&relationships, from_table, to_table)
    }

    pub fn into_parts(self) -> R {
        self.repository
    }
}

fn build_relationship_suggestions(catalog: &[TableProfile]) -> Vec<RelationshipSuggestion> {
    let mut suggestions = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (left_index, left) in catalog.iter().enumerate() {
        for right in catalog.iter().skip(left_index + 1) {
            if left.table_name.eq_ignore_ascii_case(&right.table_name) {
                continue;
            }

            if let Some(relationship) = suggest_foreign_key_relationship(left, right) {
                if seen.insert(signature(&relationship.relationship)) {
                    suggestions.push(relationship);
                }
            }
            if let Some(relationship) = suggest_foreign_key_relationship(right, left) {
                if seen.insert(signature(&relationship.relationship)) {
                    suggestions.push(relationship);
                }
            }

            if let Some(relationship) = suggest_same_field_relationship(left, right) {
                if seen.insert(signature(&relationship.relationship)) {
                    suggestions.push(relationship);
                }
            }
        }
    }

    suggestions
}

fn suggest_foreign_key_relationship(
    child: &TableProfile,
    parent: &TableProfile,
) -> Option<RelationshipSuggestion> {
    let parent_id = parent
        .fields
        .iter()
        .find(|field| field.name.eq_ignore_ascii_case("id"))?;

    for field in &child.fields {
        if !looks_like_foreign_key(&field.name) {
            continue;
        }

        let key = normalize_name(strip_fk_suffix(&field.name));
        if key == normalize_name(&parent.table_name)
            || key == normalize_name(&singularize(&parent.table_name))
        {
            return Some(suggested_relationship(
                &child.table_name,
                &field.name,
                &parent.table_name,
                &parent_id.name,
                "foreign key style match",
            ));
        }
    }

    None
}

fn suggest_same_field_relationship(
    left: &TableProfile,
    right: &TableProfile,
) -> Option<RelationshipSuggestion> {
    for left_field in &left.fields {
        if left_field.name.eq_ignore_ascii_case("id") || looks_like_foreign_key(&left_field.name) {
            continue;
        }
        let right_field = right
            .fields
            .iter()
            .find(|field| field.name.eq_ignore_ascii_case(&left_field.name))?;

        return Some(suggested_relationship(
            &left.table_name,
            &left_field.name,
            &right.table_name,
            &right_field.name,
            "same field name match",
        ));
    }

    None
}

fn suggested_relationship(
    left_table: &str,
    left_column: &str,
    right_table: &str,
    right_column: &str,
    reason: &str,
) -> RelationshipSuggestion {
    RelationshipSuggestion {
        relationship: Relationship {
            id: RelationshipId::new(),
            name: format!("{left_table}_{right_table}"),
            left_table: left_table.to_owned(),
            left_column: left_column.to_owned(),
            right_table: right_table.to_owned(),
            right_column: right_column.to_owned(),
            join_type: JoinType::Inner,
            cardinality: JoinCardinality::ManyToOne,
            confirmed_by_user: false,
        },
        reason: reason.to_owned(),
    }
}

fn signature(relationship: &Relationship) -> String {
    format!(
        "{}:{}:{}:{}",
        normalize_name(&relationship.left_table),
        normalize_name(&relationship.left_column),
        normalize_name(&relationship.right_table),
        normalize_name(&relationship.right_column)
    )
}

fn looks_like_foreign_key(column: &str) -> bool {
    column
        .strip_suffix("_id")
        .is_some_and(|prefix| !prefix.is_empty())
}

fn strip_fk_suffix(column: &str) -> &str {
    column.strip_suffix("_id").unwrap_or(column)
}

fn singularize(value: &str) -> String {
    let normalized = normalize_name(value);
    if let Some(stripped) = normalized.strip_suffix("es") {
        if !stripped.is_empty() {
            return stripped.to_owned();
        }
    }
    if let Some(stripped) = normalized.strip_suffix('s') {
        if !stripped.is_empty() {
            return stripped.to_owned();
        }
    }
    normalized
}

fn normalize_name(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

impl<R, A> SemanticService<R, A>
where
    R: AppRepository,
    A: AnalyticsEngine,
{
    pub fn new(repository: R, analytics: A) -> Self {
        Self {
            repository,
            analytics,
        }
    }

    pub fn list_semantic_suggestions(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<crate::domain::SemanticSuggestion>> {
        let suggestions = self.analytics.suggest_semantic_roles(table_name)?;
        let confirmed = self
            .repository
            .list_semantic_roles(project_id, table_name)?;
        let mut confirmed_by_column: HashMap<String, crate::domain::SemanticRole> = HashMap::new();

        for role in confirmed {
            confirmed_by_column.insert(role.column_name.clone(), role);
        }

        Ok(suggestions
            .into_iter()
            .map(|suggestion| {
                let confirmed_role = confirmed_by_column.get(&suggestion.column_name);
                crate::domain::SemanticSuggestion {
                    confirmed_role: confirmed_role.map(|role| role.role.clone()),
                    confirmed_by_user: confirmed_role
                        .map(|role| role.confirmed_by_user)
                        .unwrap_or(false),
                    ..suggestion
                }
            })
            .collect())
    }

    pub fn confirm_semantic_role(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
        column_name: &str,
        role: crate::domain::SemanticRoleKind,
    ) -> CoreResult<()> {
        self.repository.upsert_semantic_role(
            project_id,
            &crate::domain::SemanticRole {
                table_name: table_name.to_owned(),
                column_name: column_name.to_owned(),
                role,
                confirmed_by_user: true,
            },
        )
    }

    pub fn reject_semantic_role(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
        column_name: &str,
    ) -> CoreResult<()> {
        self.repository
            .clear_semantic_role(project_id, table_name, column_name)
    }

    pub fn into_parts(self) -> (R, A) {
        (self.repository, self.analytics)
    }
}

#[allow(dead_code)]
fn serialize_plan_json(plan: &TemplateAnalysisPlan) -> String {
    let mut fields = vec![
        format!("\"analysis_kind\":\"{}\"", plan.analysis_kind),
        format!("\"table_name\":{}", json_string(plan.table_name.as_deref())),
        format!("\"metric_key\":{}", json_string(plan.metric_key.as_deref())),
        format!(
            "\"dimension_key\":{}",
            json_string(plan.dimension_key.as_deref())
        ),
        format!(
            "\"subject_id_column\":{}",
            json_string(plan.subject_id_column.as_deref())
        ),
        format!(
            "\"time_column\":{}",
            json_string(plan.time_column.as_deref())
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
            .map(|warning| json_string(Some(warning.as_str())))
            .collect::<Vec<_>>()
            .join(",");
        fields.push(format!("\"warnings\":[{warnings}]"));
    } else {
        fields.push("\"warnings\":[]".to_owned());
    }
    fields.push(format!("\"sql\":{}", json_string(plan.sql.as_deref())));
    format!("{{{}}}", fields.join(","))
}

fn serialize_template_analysis_sql_plan_json(plan: &TemplateAnalysisSqlPlan) -> String {
    let mut fields = vec![
        format!("\"analysis_kind\":\"{}\"", plan.plan.analysis_kind),
        format!(
            "\"table_name\":{}",
            json_string(plan.plan.table_name.as_deref())
        ),
        format!(
            "\"metric_key\":{}",
            json_string(plan.plan.metric_key.as_deref())
        ),
        format!(
            "\"metric_snapshot\":{}",
            json_string(plan.metric_snapshot.as_deref())
        ),
        format!(
            "\"dimension_key\":{}",
            json_string(plan.plan.dimension_key.as_deref())
        ),
        format!(
            "\"dimension_snapshot\":{}",
            json_string(plan.dimension_snapshot.as_deref())
        ),
        format!(
            "\"subject_id_column\":{}",
            json_string(plan.plan.subject_id_column.as_deref())
        ),
        format!(
            "\"time_column\":{}",
            json_string(plan.plan.time_column.as_deref())
        ),
        format!(
            "\"grain\":{}",
            plan.plan
                .grain
                .map(|grain| format!("\"{grain}\""))
                .unwrap_or_else(|| "null".to_owned())
        ),
        format!(
            "\"limit\":{}",
            plan.plan
                .limit
                .map(|limit| limit.to_string())
                .unwrap_or_else(|| "null".to_owned())
        ),
    ];
    if !plan.plan.warnings.is_empty() {
        let warnings = plan
            .plan
            .warnings
            .iter()
            .map(|warning| json_string(Some(warning.as_str())))
            .collect::<Vec<_>>()
            .join(",");
        fields.push(format!("\"warnings\":[{warnings}]"));
    } else {
        fields.push("\"warnings\":[]".to_owned());
    }
    fields.push(format!("\"sql\":{}", json_string(plan.plan.sql.as_deref())));
    format!("{{{}}}", fields.join(","))
}

fn json_string(value: Option<&str>) -> String {
    match value {
        Some(value) => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")),
        None => "null".to_owned(),
    }
}

fn build_report_fragment(
    run: &AnalysisRun,
    plan: &TemplateAnalysisSqlPlan,
    sql: &AnalysisSql,
    rows: &[crate::domain::AnalysisResultRow],
    warnings: &[AnalysisWarning],
) -> ReportFragment {
    let issue = plan
        .plan
        .table_name
        .as_deref()
        .map(|table| format!("{} analysis for `{table}`", plan.plan.analysis_kind))
        .unwrap_or_else(|| format!("{} analysis", plan.plan.analysis_kind));
    let analysis_plan = if plan.plan.warnings.is_empty() {
        "No extra plan warnings.".to_owned()
    } else {
        plan.plan.warnings.join("; ")
    };
    let metric_scope = format!(
        "metric={}, dimension={}, time={}, grain={}, limit={}, metric_snapshot={}, dimension_snapshot={}",
        plan.plan.metric_key.as_deref().unwrap_or("-"),
        plan.plan.dimension_key.as_deref().unwrap_or("-"),
        plan.plan.time_column.as_deref().unwrap_or("-"),
        plan.plan
            .grain
            .map(|grain| grain.to_string())
            .unwrap_or_else(|| "-".to_owned()),
        plan.plan
            .limit
            .map(|limit| limit.to_string())
            .unwrap_or_else(|| "-".to_owned()),
        plan.metric_snapshot.as_deref().unwrap_or("-"),
        plan.dimension_snapshot.as_deref().unwrap_or("-")
    );
    let results = if rows.is_empty() {
        "No result rows.".to_owned()
    } else {
        rows.iter()
            .map(|row| row.row_json.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let conclusion = if rows.is_empty() {
        "No rows were returned.".to_owned()
    } else {
        format!("Returned {} row(s).", rows.len())
    };
    let facts = vec![
        format!("analysis_id={}", run.id),
        format!("analysis_type={}", run.analysis_type),
        format!("row_count={}", rows.len()),
        format!(
            "metric_key={}",
            plan.plan.metric_key.as_deref().unwrap_or("-")
        ),
        format!(
            "dimension_key={}",
            plan.plan.dimension_key.as_deref().unwrap_or("-")
        ),
        format!(
            "metric_snapshot={}",
            plan.metric_snapshot.as_deref().unwrap_or("-")
        ),
        format!(
            "dimension_snapshot={}",
            plan.dimension_snapshot.as_deref().unwrap_or("-")
        ),
    ];
    let interpretations = vec![
        conclusion.clone(),
        if rows.is_empty() {
            "The result set is empty, so this fragment is only a structural snapshot.".to_owned()
        } else {
            format!(
                "The query returned {} row(s) for further review.",
                rows.len()
            )
        },
    ];
    let hypotheses = if rows.is_empty() {
        vec![
            "The selected table or filters may be too narrow.".to_owned(),
            "The metric may not exist for the current slice.".to_owned(),
        ]
    } else {
        vec!["The observed rows should be checked against the original question.".to_owned()]
    };
    let next_steps = if rows.is_empty() {
        vec![
            "Check the selected table and filters.".to_owned(),
            "Confirm whether a different metric or time grain is needed.".to_owned(),
        ]
    } else {
        vec![
            "Review the rendered rows and compare them against the question.".to_owned(),
            "Refine the metric or dimension if the result is too broad.".to_owned(),
        ]
    };
    let sort_key = Some(format!(
        "{}|{}",
        run.created_at.as_deref().unwrap_or(""),
        run.id
    ));

    ReportFragment {
        analysis_id: run.id,
        project_id: run.project_id,
        session_id: run.session_id,
        analysis_type: run.analysis_type.clone(),
        issue,
        analysis_plan,
        metric_scope,
        sql: sql.sql.clone(),
        results,
        conclusion,
        facts,
        interpretations,
        hypotheses,
        next_steps,
        warnings: warnings
            .iter()
            .map(|warning| warning.warning.clone())
            .collect(),
        sort_key,
        created_at: None,
    }
}

fn build_report_fragment_from_run(
    run: &AnalysisRun,
    sql: &AnalysisSql,
    rows: &[crate::domain::AnalysisResultRow],
    warnings: &[AnalysisWarning],
) -> ReportFragment {
    let results = if rows.is_empty() {
        "No result rows.".to_owned()
    } else {
        rows.iter()
            .map(|row| row.row_json.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let conclusion = if rows.is_empty() {
        "No rows were returned.".to_owned()
    } else {
        format!("Returned {} row(s).", rows.len())
    };
    let facts = vec![
        format!("analysis_id={}", run.id),
        format!("analysis_type={}", run.analysis_type),
        format!("row_count={}", rows.len()),
        format!(
            "session_id={}",
            run.session_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "-".to_owned())
        ),
    ];
    let interpretations = vec![
        conclusion.clone(),
        "This fragment was reconstructed from stored analysis history.".to_owned(),
    ];
    let hypotheses = if rows.is_empty() {
        vec!["Historical run returned no rows.".to_owned()]
    } else {
        vec!["Historical results should remain stable when re-exported.".to_owned()]
    };
    let next_steps = if rows.is_empty() {
        vec!["Re-run the analysis with broader filters if needed.".to_owned()]
    } else {
        vec!["Compare this result against later runs to spot drift.".to_owned()]
    };
    let sort_key = Some(format!(
        "{}|{}",
        run.created_at.as_deref().unwrap_or(""),
        run.id
    ));

    ReportFragment {
        analysis_id: run.id,
        project_id: run.project_id,
        session_id: run.session_id,
        analysis_type: run.analysis_type.clone(),
        issue: run
            .question
            .clone()
            .unwrap_or_else(|| format!("{} analysis", run.analysis_type)),
        analysis_plan: run.plan_json.clone(),
        metric_scope: run.plan_json.clone(),
        sql: sql.sql.clone(),
        results,
        conclusion,
        facts,
        interpretations,
        hypotheses,
        next_steps,
        warnings: warnings
            .iter()
            .map(|warning| warning.warning.clone())
            .collect(),
        sort_key,
        created_at: run.created_at.clone(),
    }
}

pub fn render_report_markdown(title: &str, fragments: &[ReportFragment]) -> String {
    let mut markdown = String::new();
    markdown.push_str(&format!("# {title}\n\n"));

    if fragments.is_empty() {
        markdown.push_str("## 问题\n\n暂无分析结果。\n\n");
        markdown.push_str("## 分析计划\n\n暂无分析计划。\n\n");
        markdown.push_str("## 指标口径\n\n暂无指标口径。\n\n");
        markdown.push_str("## SQL\n\n暂无 SQL。\n\n");
        markdown.push_str("## 结果\n\n暂无结果。\n\n");
        markdown.push_str("## 结论\n\n");
        markdown.push_str("### 数据支持\n\n暂无数据支持。\n\n");
        markdown.push_str("### 解释\n\n暂无解释。\n\n");
        markdown.push_str("### 假设\n\n暂无假设。\n\n");
        markdown.push_str(
            "### 下一步\n\n先执行 `growthing analyze trend` 或 `growthing analyze breakdown`。\n\n",
        );
        markdown.push_str("## 警告\n\n- 暂无警告。\n");
        return markdown;
    }

    for (index, fragment) in fragments.iter().enumerate() {
        if fragments.len() > 1 {
            markdown.push_str(&format!("## 片段 {}\n\n", index + 1));
        }
        markdown.push_str("## 问题\n\n");
        markdown.push_str(&fragment.issue);
        markdown.push_str("\n\n## 分析计划\n\n");
        markdown.push_str(&fragment.analysis_plan);
        markdown.push_str("\n\n## 指标口径\n\n");
        markdown.push_str(&fragment.metric_scope);
        markdown.push_str("\n\n## SQL\n\n```sql\n");
        markdown.push_str(&fragment.sql);
        markdown.push_str("\n```\n\n## 结果\n\n```json\n");
        markdown.push_str(&fragment.results);
        markdown.push_str("\n```\n\n## 结论\n\n### 数据支持\n\n");
        markdown.push_str(&fragment.conclusion);
        markdown.push_str("\n\n");
        if fragment.facts.is_empty() {
            markdown.push_str("暂无事实快照。\n\n");
        } else {
            for fact in &fragment.facts {
                markdown.push_str("- ");
                markdown.push_str(fact);
                markdown.push('\n');
            }
            markdown.push('\n');
        }
        markdown.push_str("### 解释\n\n");
        if fragment.interpretations.is_empty() {
            markdown.push_str("基于上述 SQL 返回结果形成当前结论。\n\n");
        } else {
            for interpretation in &fragment.interpretations {
                markdown.push_str("- ");
                markdown.push_str(interpretation);
                markdown.push('\n');
            }
            markdown.push('\n');
        }
        markdown.push_str("### 假设\n\n");
        if fragment.hypotheses.is_empty() {
            markdown.push_str("该片段未记录额外假设。\n\n");
        } else {
            for hypothesis in &fragment.hypotheses {
                markdown.push_str("- ");
                markdown.push_str(hypothesis);
                markdown.push('\n');
            }
            markdown.push('\n');
        }
        markdown.push_str("### 下一步\n\n");
        if fragment.next_steps.is_empty() {
            markdown.push_str("复核指标口径，并根据问题继续拆解或补充分析。\n\n");
        } else {
            for step in &fragment.next_steps {
                markdown.push_str("- ");
                markdown.push_str(step);
                markdown.push('\n');
            }
            markdown.push('\n');
        }
        markdown.push_str("## 警告\n\n");
        if fragment.warnings.is_empty() {
            markdown.push_str("- 暂无警告。\n");
        } else {
            for warning in &fragment.warnings {
                markdown.push_str("- ");
                markdown.push_str(warning);
                markdown.push('\n');
            }
        }
        if index + 1 < fragments.len() {
            markdown.push('\n');
        }
    }

    markdown
}

fn count_json_fields(row_json: &str) -> usize {
    if row_json.len() < 2 {
        0
    } else {
        row_json
            .trim_start_matches('{')
            .trim_end_matches('}')
            .split(',')
            .count()
    }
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
    rows: &[crate::domain::AnalysisResultRow],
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

fn query_result_to_rows(
    analysis_id: AnalysisId,
    result: QueryResult,
) -> Vec<crate::domain::AnalysisResultRow> {
    let QueryResult { columns, rows } = result;
    rows.into_iter()
        .enumerate()
        .map(|(row_index, row)| {
            let pairs = columns
                .iter()
                .zip(row.iter())
                .map(|(column, value)| {
                    format!("\"{}\":{}", escape_json(column), json_string(Some(value)))
                })
                .collect::<Vec<_>>()
                .join(",");
            crate::domain::AnalysisResultRow {
                analysis_id,
                row_index: row_index as i64,
                row_json: format!("{{{pairs}}}"),
            }
        })
        .collect()
}

fn escape_json(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn build_trend_sql(plan: &TemplateAnalysisPlan) -> CoreResult<String> {
    let table = plan
        .table_name
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
    let time_column = plan
        .time_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("time column is required".to_owned()))?;
    let metric = plan
        .metric_key
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("metric key is required".to_owned()))?;
    let grain = plan
        .grain
        .ok_or_else(|| CoreError::InvalidInput("time grain is required".to_owned()))?;
    let grain_sql = match grain {
        TimeGrain::Day => "day",
        TimeGrain::Week => "week",
        TimeGrain::Month => "month",
    };
    Ok(format!(
        "SELECT date_trunc('{grain_sql}', {time_column}) AS bucket, count(*) AS {metric} FROM {table} GROUP BY 1 ORDER BY 1"
    ))
}

fn build_breakdown_sql(plan: &TemplateAnalysisPlan) -> CoreResult<String> {
    let table = plan
        .table_name
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
    let dimension = plan
        .dimension_key
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("dimension key is required".to_owned()))?;
    let metric = plan
        .metric_key
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("metric key is required".to_owned()))?;
    let limit = plan.limit.unwrap_or(20);
    Ok(format!(
        "SELECT {dimension} AS dimension_value, count(*) AS {metric}, count(*) * 1.0 / sum(count(*)) OVER () AS share FROM {table} GROUP BY 1 ORDER BY 2 DESC, 1 ASC LIMIT {limit}"
    ))
}

fn sql_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn sql_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn build_funnel_sql(plan: &TemplateAnalysisPlan) -> CoreResult<String> {
    let table = plan
        .table_name
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
    let subject_id = plan
        .subject_id_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("subject id column is required".to_owned()))?;
    let time_column = plan
        .time_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("time column is required".to_owned()))?;
    let behavior_column = plan
        .behavior_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("behavior column is required".to_owned()))?;
    if plan.funnel_steps.len() < 2 {
        return Err(CoreError::InvalidInput(
            "funnel analysis requires at least two steps".to_owned(),
        ));
    }

    let steps = plan
        .funnel_steps
        .iter()
        .map(|step| sql_string(step))
        .collect::<Vec<_>>();
    let limit = plan.limit.unwrap_or(100);
    let mut ctes = Vec::new();
    ctes.push(format!(
        "base AS (SELECT {subject_id} AS subject_id, {time_column} AS event_time, {behavior_column} AS behavior_value FROM {table})",
        subject_id = sql_identifier(subject_id),
        time_column = sql_identifier(time_column),
        behavior_column = sql_identifier(behavior_column),
        table = sql_identifier(table)
    ));
    ctes.push(format!(
        "step_1 AS (SELECT DISTINCT subject_id FROM base WHERE behavior_value = {})",
        steps[0]
    ));
    for index in 1..steps.len() {
        ctes.push(format!(
            "step_{step} AS (SELECT DISTINCT b.subject_id FROM base b JOIN step_{prev} p ON b.subject_id = p.subject_id WHERE b.behavior_value = {value} AND b.event_time >= (SELECT min(event_time) FROM base WHERE subject_id = b.subject_id AND behavior_value = {prev_value}))",
            step = index + 1,
            prev = index,
            value = steps[index],
            prev_value = steps[index - 1],
        ));
    }

    let mut selects = Vec::new();
    selects.push(format!(
        "SELECT 1 AS step_index, {step_value} AS step_value, count(*) AS users, 1.0 AS conversion_rate FROM step_1",
        step_value = steps[0]
    ));
    for index in 1..steps.len() {
        selects.push(format!(
            "SELECT {step_index} AS step_index, {step_value} AS step_value, count(*) AS users, count(*) * 1.0 / nullif((SELECT count(*) FROM step_1), 0) AS conversion_rate FROM step_{step}",
            step_index = index + 1,
            step_value = steps[index],
            step = index + 1
        ));
    }

    Ok(format!(
        "WITH {ctes} {selects} ORDER BY step_index ASC LIMIT {limit}",
        ctes = ctes.join(", "),
        selects = selects.join(" UNION ALL ")
    ))
}

fn build_retention_sql(plan: &TemplateAnalysisPlan) -> CoreResult<String> {
    let table = plan
        .table_name
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
    let subject_id = plan
        .subject_id_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("subject id column is required".to_owned()))?;
    let time_column = plan
        .time_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("time column is required".to_owned()))?;
    let behavior_column = plan
        .behavior_column
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("behavior column is required".to_owned()))?;
    let cohort_value = plan
        .cohort_value
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("cohort value is required".to_owned()))?;
    let return_value = plan
        .return_value
        .as_deref()
        .ok_or_else(|| CoreError::InvalidInput("return value is required".to_owned()))?;
    let days = plan
        .retention_days
        .or(plan.max_window_days)
        .ok_or_else(|| CoreError::InvalidInput("retention days is required".to_owned()))?;
    let limit = plan.limit.unwrap_or(100);

    Ok(format!(
        "WITH events AS (SELECT {subject_id} AS subject_id, CAST({time_column} AS DATE) AS event_date, {behavior_column} AS behavior_value FROM {table}), cohort AS (SELECT subject_id, min(event_date) AS cohort_date FROM events WHERE behavior_value = {cohort_value} GROUP BY 1), retained AS (SELECT c.cohort_date, count(DISTINCT c.subject_id) AS cohort_size, count(DISTINCT CASE WHEN e.behavior_value = {return_value} AND e.event_date > c.cohort_date AND e.event_date <= c.cohort_date + {days} THEN c.subject_id END) AS retained_users FROM cohort c LEFT JOIN events e ON e.subject_id = c.subject_id GROUP BY 1) SELECT cohort_date, cohort_size, retained_users, retained_users * 1.0 / nullif(cohort_size, 0) AS retention_rate FROM retained ORDER BY cohort_date ASC LIMIT {limit}",
        subject_id = sql_identifier(subject_id),
        time_column = sql_identifier(time_column),
        behavior_column = sql_identifier(behavior_column),
        table = sql_identifier(table),
        cohort_value = sql_string(cohort_value),
        return_value = sql_string(return_value),
        days = days,
        limit = limit
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use uuid::Uuid;

    use crate::domain::{
        AnalysisId, AnalysisIntent, AnalysisRun, AnalysisSpec, AnalysisStatus, AskResult,
        CheckUpdatesResult, DataSource, DataSourceId, DbConnectionConfig, DimensionDefinition,
        FieldProfile, FileTrackerRecord, ImportStatus, IndustryTemplate, JoinCardinality, JoinType,
        MetricDefinition, MetricVersion, ProjectDataFile, ProjectId, Relationship, RelationshipId,
        ReportFragment, SemanticRole, SemanticRoleKind, SemanticSuggestion, SourceKind,
        TableProfile, TemplateAnalysisKind, TemplateAnalysisRequest,
    };
    use crate::ports::{
        AnalyticsEngine, AppRepository, CoreResult, ImportProgress, LlmClassification,
        LlmClassifyRequest, LlmClient, LlmNameTableRequest, LlmNameTableResponse, LlmPlanRequest,
        LlmPlanResponse, LlmStreamEvent, LlmSummarizeRequest, LlmSummary, ProjectPaths,
        QueryResult,
    };

    use super::*;

    #[test]
    fn init_project_saves_project_and_initializes_analytics() {
        let project = ProjectBootstrapper::build("demo", "/tmp/growthing-demo");
        let mut service = ProjectService::new(FakeRepository::default(), FakeAnalytics::default());

        let initialized = service.init_project(project).expect("project init");
        let (repo, analytics) = service.into_parts();

        assert_eq!(initialized.name, "demo");
        assert!(repo.initialized);
        assert!(analytics.initialized);
    }

    #[test]
    fn bootstrapper_sets_default_model_path_inside_project() {
        let project = ProjectBootstrapper::build("demo", "/tmp/growthing-demo");

        assert_eq!(project.config.model.model_name, "Qwen-0.8B");
        assert_eq!(
            project.config.model.model_path,
            PathBuf::from("/tmp/growthing-demo/models/Qwen-0.8B.gguf")
        );
        assert_eq!(project.config.model.quantization, "UD-Q4_K_XL");
    }

    #[test]
    fn render_report_markdown_includes_report_snapshot_sections() {
        let fragment = ReportFragment {
            analysis_id: AnalysisId::from_uuid(
                Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap(),
            ),
            project_id: ProjectId::from_uuid(
                Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap(),
            ),
            session_id: None,
            analysis_type: TemplateAnalysisKind::Trend,
            issue: "trend analysis for `events`".to_owned(),
            analysis_plan: "analysis_kind=Trend".to_owned(),
            metric_scope: "metric=event_count, dimension=-, time=created_at, grain=Day, limit=20"
                .to_owned(),
            sql: "select 1".to_owned(),
            results: "{\"value\":1}".to_owned(),
            conclusion: "Returned 1 row(s).".to_owned(),
            facts: vec![
                "analysis_id=00000000-0000-0000-0000-000000000001".to_owned(),
                "row_count=1".to_owned(),
            ],
            interpretations: vec![
                "Returned 1 row(s).".to_owned(),
                "The query returned 1 row(s) for further review.".to_owned(),
            ],
            hypotheses: vec![
                "The observed rows should be checked against the original question.".to_owned(),
            ],
            next_steps: vec![
                "Review the rendered rows and compare them against the question.".to_owned(),
            ],
            warnings: vec!["query returned no rows".to_owned()],
            sort_key: Some("2026-05-22T10:00:00Z|00000000-0000-0000-0000-000000000001".to_owned()),
            created_at: Some("2026-05-22T10:00:00Z".to_owned()),
        };

        let rendered = render_report_markdown("Demo Project", &[fragment]);

        let expected = r#"# Demo Project

## 问题

trend analysis for `events`

## 分析计划

analysis_kind=Trend

## 指标口径

metric=event_count, dimension=-, time=created_at, grain=Day, limit=20

## SQL

```sql
select 1
```

## 结果

```json
{"value":1}
```

## 结论

### 数据支持

Returned 1 row(s).

- analysis_id=00000000-0000-0000-0000-000000000001
- row_count=1

### 解释

- Returned 1 row(s).
- The query returned 1 row(s) for further review.

### 假设

- The observed rows should be checked against the original question.

### 下一步

- Review the rendered rows and compare them against the question.

## 警告

- query returned no rows
"#;

        assert_eq!(rendered, expected);
    }

    #[derive(Default)]
    struct FakeRepository {
        initialized: bool,
        analysis_runs: Vec<AnalysisRun>,
        analysis_sql: Option<AnalysisSql>,
        analysis_results: Vec<crate::domain::AnalysisResultRow>,
        analysis_warnings: Vec<AnalysisWarning>,
    }

    impl AppRepository for FakeRepository {
        fn initialize_project(
            &mut self,
            _project: &Project,
            _data_file: &ProjectDataFile,
        ) -> CoreResult<()> {
            self.initialized = true;
            Ok(())
        }

        fn save_project(&mut self, _project: &Project) -> CoreResult<()> {
            Ok(())
        }

        fn get_project(&self, _id: ProjectId) -> CoreResult<Option<Project>> {
            Ok(None)
        }

        fn get_project_by_root(&self, _root: &Path) -> CoreResult<Option<Project>> {
            Ok(None)
        }

        fn save_data_source(
            &mut self,
            _project_id: ProjectId,
            _source: &DataSource,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn save_table_profile(
            &mut self,
            _project_id: ProjectId,
            _profile: &TableProfile,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_table_profiles(&self, _project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
            Ok(vec![TableProfile {
                table_name: "events".to_owned(),
                estimated_rows: Some(0),
                fields: vec![
                    FieldProfile {
                        name: "created_at".to_owned(),
                        data_type: "TIMESTAMP".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: None,
                        top_values: Vec::new(),
                        semantic_role: Some(SemanticRoleKind::Time),
                    },
                    FieldProfile {
                        name: "value".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: None,
                        top_values: Vec::new(),
                        semantic_role: Some(SemanticRoleKind::NumericMeasure),
                    },
                    FieldProfile {
                        name: "channel".to_owned(),
                        data_type: "VARCHAR".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: None,
                        top_values: Vec::new(),
                        semantic_role: Some(SemanticRoleKind::CategoricalDimension),
                    },
                ],
            }])
        }

        fn list_semantic_roles(
            &self,
            _project_id: ProjectId,
            _table_name: &str,
        ) -> CoreResult<Vec<SemanticRole>> {
            Ok(Vec::new())
        }

        fn list_semantic_roles_for_project(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<SemanticRole>> {
            Ok(vec![
                SemanticRole {
                    table_name: "events".to_owned(),
                    column_name: "user_id".to_owned(),
                    role: SemanticRoleKind::SubjectId,
                    confirmed_by_user: true,
                },
                SemanticRole {
                    table_name: "events".to_owned(),
                    column_name: "created_at".to_owned(),
                    role: SemanticRoleKind::Time,
                    confirmed_by_user: true,
                },
            ])
        }

        fn upsert_semantic_role(
            &mut self,
            _project_id: ProjectId,
            _role: &SemanticRole,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn clear_semantic_role(
            &mut self,
            _project_id: ProjectId,
            _table_name: &str,
            _column_name: &str,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn save_relationship(
            &mut self,
            _project_id: ProjectId,
            _relationship: &Relationship,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_relationships(&self, _project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
            Ok(vec![Relationship {
                id: RelationshipId::new(),
                name: "orders_users".to_owned(),
                left_table: "orders".to_owned(),
                left_column: "user_id".to_owned(),
                right_table: "users".to_owned(),
                right_column: "id".to_owned(),
                join_type: JoinType::Inner,
                cardinality: JoinCardinality::ManyToOne,
                confirmed_by_user: true,
            }])
        }

        fn list_templates(&self, _project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>> {
            Ok(Vec::new())
        }

        fn save_metric_definition(
            &mut self,
            _project_id: ProjectId,
            _metric: &MetricDefinition,
            _version: &MetricVersion,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_metric_definitions(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<MetricDefinition>> {
            Ok(vec![MetricDefinition {
                id: crate::MetricId::new(),
                project_id: ProjectId::new(),
                key: "event_count".to_owned(),
                display_name: "Event Count".to_owned(),
                current_version: 1,
                current_expression_json: Some("count(*)".to_owned()),
                current_filters_json: Some("[]".to_owned()),
                current_time_field_json: None,
                current_description: None,
                current_version_created_at: Some("2026-05-22T00:00:00Z".to_owned()),
                created_at: None,
                updated_at: None,
            }])
        }

        fn save_dimension_definition(
            &mut self,
            _project_id: ProjectId,
            _dimension: &DimensionDefinition,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_dimension_definitions(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<DimensionDefinition>> {
            Ok(vec![DimensionDefinition {
                id: crate::DimensionId::new(),
                project_id: ProjectId::new(),
                key: "channel".to_owned(),
                display_name: "Channel".to_owned(),
                source_table: "events".to_owned(),
                source_column: "channel".to_owned(),
                description: None,
                current_version: Some(1),
                created_at: None,
                updated_at: None,
            }])
        }

        fn save_analysis_run(
            &mut self,
            _run: &AnalysisRun,
            _sql: Option<&crate::domain::AnalysisSql>,
            _results: &[crate::domain::AnalysisResultRow],
            _warnings: &[AnalysisWarning],
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_analysis_runs(&self, _project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
            Ok(self.analysis_runs.clone())
        }

        fn list_analysis_results(
            &self,
            analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Vec<crate::domain::AnalysisResultRow>> {
            Ok(self
                .analysis_results
                .iter()
                .cloned()
                .filter(|row| row.analysis_id == analysis_id)
                .collect())
        }

        fn get_analysis_sql(
            &self,
            analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Option<crate::domain::AnalysisSql>> {
            Ok(self
                .analysis_sql
                .clone()
                .filter(|sql| sql.analysis_id == analysis_id))
        }

        fn list_analysis_warnings(
            &self,
            analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Vec<AnalysisWarning>> {
            Ok(self
                .analysis_warnings
                .iter()
                .cloned()
                .filter(|warning| warning.analysis_id == analysis_id)
                .collect())
        }

        fn save_report_fragment(&mut self, _fragment: &ReportFragment) -> CoreResult<()> {
            Ok(())
        }

        fn list_report_fragments(&self, _project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
            Ok(Vec::new())
        }
    }

    #[derive(Default)]
    struct FakeAnalytics {
        initialized: bool,
    }

    #[derive(Default)]
    struct FakeLlm;

    impl AnalyticsEngine for FakeAnalytics {
        fn initialize(&mut self, _paths: &ProjectPaths) -> CoreResult<()> {
            self.initialized = true;
            Ok(())
        }

        fn import_csv(
            &mut self,
            table_name: &str,
            source: &Path,
            progress: &mut dyn FnMut(ImportProgress),
        ) -> CoreResult<DataSource> {
            progress(ImportProgress {
                stage: "import".to_owned(),
                message: "fake import complete".to_owned(),
                rows_processed: Some(0),
            });
            Ok(DataSource {
                id: DataSourceId::new(),
                table_name: table_name.to_owned(),
                source_path: source.to_path_buf(),
                status: ImportStatus::Completed,
                row_count: Some(0),
                source_kind: SourceKind::File,
                is_watched: false,
            })
        }

        fn profile_table(&self, table_name: &str, _sample_rows: u64) -> CoreResult<TableProfile> {
            Ok(TableProfile {
                table_name: table_name.to_owned(),
                estimated_rows: Some(0),
                fields: vec![FieldProfile {
                    name: "id".to_owned(),
                    data_type: "VARCHAR".to_owned(),
                    null_ratio: Some(0.0),
                    estimated_distinct_count: Some(0),
                    top_values: Vec::new(),
                    semantic_role: None,
                }],
            })
        }

        fn suggest_semantic_roles(&self, table_name: &str) -> CoreResult<Vec<SemanticSuggestion>> {
            Ok(vec![SemanticSuggestion {
                table_name: table_name.to_owned(),
                column_name: "user_id".to_owned(),
                data_type: "TEXT".to_owned(),
                suggested_role: SemanticRoleKind::SubjectId,
                confirmed_role: None,
                confirmed_by_user: false,
                reason: "name contains id".to_owned(),
            }])
        }

        fn validate_readonly_sql(&self, _sql: &str) -> CoreResult<()> {
            Ok(())
        }

        fn execute_readonly_sql(&self, _sql: &str) -> CoreResult<QueryResult> {
            Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
            })
        }

        fn preview_sql(&self, _sql: &str, _limit: usize) -> CoreResult<crate::ports::SqlPreview> {
            Ok(crate::ports::SqlPreview {
                columns: vec![crate::ports::SqlPreviewColumn {
                    name: "value".to_owned(),
                    duckdb_type: "INTEGER".to_owned(),
                }],
                rows: vec![vec!["1".to_owned()]],
                displayed_rows: 1,
                total_rows: Some(1),
                truncated: false,
                elapsed_ms: 1,
            })
        }

        fn import_file(
            &mut self,
            _table_name: &str,
            _source: &Path,
            _progress: &mut dyn FnMut(ImportProgress),
        ) -> CoreResult<DataSource> {
            Ok(DataSource {
                id: DataSourceId::new(),
                table_name: String::new(),
                source_path: PathBuf::new(),
                status: ImportStatus::Completed,
                row_count: Some(0),
                source_kind: SourceKind::File,
                is_watched: false,
            })
        }

        fn import_directory(
            &mut self,
            _table_name: &str,
            _dir: &Path,
            _recursive: bool,
            _progress: &mut dyn FnMut(ImportProgress),
        ) -> CoreResult<DataSource> {
            Ok(DataSource {
                id: DataSourceId::new(),
                table_name: String::new(),
                source_path: PathBuf::new(),
                status: ImportStatus::Completed,
                row_count: Some(0),
                source_kind: SourceKind::Directory,
                is_watched: false,
            })
        }

        fn sync_database(
            &mut self,
            _table_name: &str,
            _config: &DbConnectionConfig,
            _progress: &mut dyn FnMut(ImportProgress),
        ) -> CoreResult<DataSource> {
            Err(CoreError::Analytics(
                "database sync not yet implemented".to_owned(),
            ))
        }

        fn check_for_updates(
            &mut self,
            _table_name: &str,
            _source_path: &Path,
            _source_kind: SourceKind,
            _recursive: bool,
            _progress: &mut dyn FnMut(ImportProgress),
        ) -> CoreResult<CheckUpdatesResult> {
            Ok(CheckUpdatesResult {
                table_name: String::new(),
                source_kind: SourceKind::File,
                added_files: Vec::new(),
                removed_files: Vec::new(),
            })
        }

        fn save_file_tracker(
            &mut self,
            _table_name: &str,
            _records: &[FileTrackerRecord],
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_file_trackers(&self, _table_name: &str) -> CoreResult<Vec<FileTrackerRecord>> {
            Ok(Vec::new())
        }

        fn remove_file_tracker(&mut self, _table_name: &str, _file_hash: &str) -> CoreResult<()> {
            Ok(())
        }

        fn clear_file_trackers(&mut self, _table_name: &str) -> CoreResult<()> {
            Ok(())
        }
    }

    impl LlmClient for FakeLlm {
        fn classify(
            &self,
            request: LlmClassifyRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<LlmClassification> {
            let kind = if request.user_message.contains("clarify") {
                "open_question"
            } else if request.user_message.contains("catalog") {
                "catalog_request"
            } else if request.user_message.contains("report") {
                "report_request"
            } else {
                "analysis"
            };
            Ok(LlmClassification {
                kind: kind.to_owned(),
                notes: vec!["fake classify".to_owned()],
            })
        }

        fn plan(
            &self,
            request: LlmPlanRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<LlmPlanResponse> {
            let plan = if request.question.contains("clarify") {
                crate::domain::AnalysisPlan {
                    id: AnalysisId::new(),
                    question: request.question,
                    language: crate::domain::LanguageMode::Bilingual,
                    status: AnalysisStatus::Planned,
                    intent: AnalysisIntent::OpenQuestion,
                    clarifying_questions: vec!["which metric?".to_owned()],
                    analysis_spec: AnalysisSpec::default(),
                    generated_sql: None,
                    expected_chart: None,
                    risk_notes: vec![],
                }
            } else if request.question.contains("trend") {
                crate::domain::AnalysisPlan {
                    id: AnalysisId::new(),
                    question: request.question,
                    language: crate::domain::LanguageMode::Bilingual,
                    status: AnalysisStatus::Planned,
                    intent: AnalysisIntent::Trend,
                    clarifying_questions: vec![],
                    analysis_spec: AnalysisSpec {
                        metric: None,
                        time_range: None,
                        dimensions: vec![],
                        steps: vec![],
                        join_path: vec!["created_at".to_owned()],
                    },
                    generated_sql: None,
                    expected_chart: Some("line".to_owned()),
                    risk_notes: vec![],
                }
            } else if request.question.contains("breakdown") {
                crate::domain::AnalysisPlan {
                    id: AnalysisId::new(),
                    question: request.question,
                    language: crate::domain::LanguageMode::Bilingual,
                    status: AnalysisStatus::Planned,
                    intent: AnalysisIntent::Breakdown,
                    clarifying_questions: vec![],
                    analysis_spec: AnalysisSpec {
                        metric: None,
                        time_range: None,
                        dimensions: vec!["channel".to_owned()],
                        steps: vec![],
                        join_path: vec![],
                    },
                    generated_sql: None,
                    expected_chart: Some("bar".to_owned()),
                    risk_notes: vec![],
                }
            } else {
                crate::domain::AnalysisPlan {
                    id: AnalysisId::new(),
                    question: request.question,
                    language: crate::domain::LanguageMode::Bilingual,
                    status: AnalysisStatus::Planned,
                    intent: AnalysisIntent::Funnel,
                    clarifying_questions: vec![],
                    analysis_spec: AnalysisSpec::default(),
                    generated_sql: None,
                    expected_chart: None,
                    risk_notes: vec![],
                }
            };
            Ok(LlmPlanResponse { plan })
        }

        fn summarize(
            &self,
            request: LlmSummarizeRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<LlmSummary> {
            if request.context.contains("table=") {
                if request.question.contains("clarify") {
                    Ok(LlmSummary {
                        answer_text: String::new(),
                        conclusion_json: r#"{"intent":"open_question","metric":"","dimension":"","time_range":"","filters":[],"unknown_terms":[],"need_clarify":true,"clarify_question":"which metric?","confidence":0.2,"warnings":["need clarification"]}"#.to_owned(),
                    })
                } else if request.question.contains("breakdown") {
                    Ok(LlmSummary {
                        answer_text: String::new(),
                        conclusion_json: r#"{"intent":"breakdown","metric":"event_count","dimension":"channel","time_range":"30d","filters":[],"unknown_terms":[],"need_clarify":false,"clarify_question":null,"confidence":0.9,"warnings":[]}"#.to_owned(),
                    })
                } else if request.question.contains("retention") {
                    Ok(LlmSummary {
                        answer_text: String::new(),
                        conclusion_json: r#"{"intent":"retention","metric":"retained_users","dimension":"","time_range":"","filters":[],"unknown_terms":[],"need_clarify":true,"clarify_question":"need subject and time","confidence":0.4,"warnings":["retention requires subject and time"]}"#.to_owned(),
                    })
                } else {
                    Ok(LlmSummary {
                        answer_text: String::new(),
                        conclusion_json: r#"{"intent":"trend","metric":"event_count","dimension":"","time_range":"30d","filters":[],"unknown_terms":[],"need_clarify":false,"clarify_question":null,"confidence":0.9,"warnings":[]}"#.to_owned(),
                    })
                }
            } else {
                Ok(LlmSummary {
                    answer_text: format!("answer: {}", request.question),
                    conclusion_json: "{\"summary\":\"done\",\"facts\":[]}".to_owned(),
                })
            }
        }

        fn name_table(
            &self,
            _request: LlmNameTableRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<LlmNameTableResponse> {
            Ok(LlmNameTableResponse {
                table_name: "events".to_owned(),
                rationale: "fake".to_owned(),
                alternatives: vec!["event_log".to_owned()],
            })
        }

        fn generate_sql_draft(
            &self,
            request: crate::sql_first::SqlDraftRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
            let sql = if request.question.contains("invalid") {
                "select unknown from events".to_owned()
            } else {
                "select count(*) as total from events".to_owned()
            };
            Ok(crate::sql_first::SqlDraftResponse { sql })
        }

        fn repair_sql_draft(
            &self,
            request: crate::sql_first::SqlRepairRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
            let sql = if request.question.contains("invalid") {
                "select still_unknown from events".to_owned()
            } else {
                "select count(*) as total from events".to_owned()
            };
            Ok(crate::sql_first::SqlRepairResponse {
                repaired: true,
                sql,
            })
        }

        fn verify_query_intent(
            &self,
            request: crate::sql_first::SqlIntentReviewRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
            if request.question.contains("clarify") {
                return Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: false,
                    reason: "need clarification".to_owned(),
                    needs_clarification: true,
                    question: "which metric?".to_owned(),
                });
            }
            Ok(crate::sql_first::SqlIntentReviewResponse {
                intent_match: true,
                reason: String::new(),
                needs_clarification: false,
                question: String::new(),
            })
        }
    }

    impl crate::ports::SmallModelIntentClient for FakeLlm {
        fn candidate_intent(
            &self,
            request: crate::ports::SmallModelIntentCandidateRequest,
            events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::ports::SmallModelIntentCandidateResponse> {
            Ok(crate::ports::SmallModelIntentCandidateResponse {
                raw_output: self
                    .summarize(
                        LlmSummarizeRequest {
                            question: request.question,
                            context: request.context,
                        },
                        events,
                    )?
                    .conclusion_json,
            })
        }

        fn repair_intent(
            &self,
            request: crate::ports::SmallModelIntentRepairRequest,
            events: &mut dyn FnMut(LlmStreamEvent),
        ) -> CoreResult<crate::ports::SmallModelIntentRepairResponse> {
            let repaired = self.repair(
                crate::ports::LlmRepairRequest {
                    raw_output: request.previous_output,
                    schema: request.context,
                    errors: vec![request.feedback],
                },
                events,
            )?;
            Ok(crate::ports::SmallModelIntentRepairResponse {
                repaired: repaired.repaired,
                payload: repaired.payload,
            })
        }
    }

    #[test]
    fn relationship_service_resolves_confirmed_relationships() {
        let service = RelationshipService::new(FakeRepository::default());
        let path = service
            .resolve_join_path(ProjectId::new(), "orders", "users")
            .expect("resolve join path");

        assert_eq!(path.steps.len(), 1);
    }

    #[test]
    fn relationship_service_suggests_foreign_key_and_same_field_matches() {
        #[derive(Default)]
        struct SuggestRepository;

        impl AppRepository for SuggestRepository {
            fn initialize_project(
                &mut self,
                _project: &Project,
                _data_file: &ProjectDataFile,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn save_project(&mut self, _project: &Project) -> CoreResult<()> {
                Ok(())
            }

            fn get_project(&self, _id: ProjectId) -> CoreResult<Option<Project>> {
                Ok(None)
            }

            fn get_project_by_root(&self, _root: &Path) -> CoreResult<Option<Project>> {
                Ok(None)
            }

            fn save_data_source(
                &mut self,
                _project_id: ProjectId,
                _source: &DataSource,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn save_table_profile(
                &mut self,
                _project_id: ProjectId,
                _profile: &TableProfile,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn list_table_profiles(&self, _project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
                Ok(vec![
                    TableProfile {
                        table_name: "orders".to_owned(),
                        estimated_rows: Some(10),
                        fields: vec![
                            FieldProfile {
                                name: "user_id".to_owned(),
                                data_type: "VARCHAR".to_owned(),
                                null_ratio: Some(0.0),
                                estimated_distinct_count: Some(5),
                                top_values: Vec::new(),
                                semantic_role: None,
                            },
                            FieldProfile {
                                name: "channel".to_owned(),
                                data_type: "VARCHAR".to_owned(),
                                null_ratio: Some(0.0),
                                estimated_distinct_count: Some(3),
                                top_values: Vec::new(),
                                semantic_role: None,
                            },
                        ],
                    },
                    TableProfile {
                        table_name: "users".to_owned(),
                        estimated_rows: Some(5),
                        fields: vec![
                            FieldProfile {
                                name: "id".to_owned(),
                                data_type: "VARCHAR".to_owned(),
                                null_ratio: Some(0.0),
                                estimated_distinct_count: Some(5),
                                top_values: Vec::new(),
                                semantic_role: None,
                            },
                            FieldProfile {
                                name: "channel".to_owned(),
                                data_type: "VARCHAR".to_owned(),
                                null_ratio: Some(0.0),
                                estimated_distinct_count: Some(3),
                                top_values: Vec::new(),
                                semantic_role: None,
                            },
                        ],
                    },
                ])
            }

            fn list_semantic_roles(
                &self,
                _project_id: ProjectId,
                _table_name: &str,
            ) -> CoreResult<Vec<SemanticRole>> {
                Ok(Vec::new())
            }

            fn list_semantic_roles_for_project(
                &self,
                _project_id: ProjectId,
            ) -> CoreResult<Vec<SemanticRole>> {
                Ok(Vec::new())
            }

            fn upsert_semantic_role(
                &mut self,
                _project_id: ProjectId,
                _role: &SemanticRole,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn clear_semantic_role(
                &mut self,
                _project_id: ProjectId,
                _table_name: &str,
                _column_name: &str,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn save_relationship(
                &mut self,
                _project_id: ProjectId,
                _relationship: &Relationship,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn list_relationships(&self, _project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
                Ok(Vec::new())
            }

            fn list_templates(&self, _project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>> {
                Ok(Vec::new())
            }

            fn save_metric_definition(
                &mut self,
                _project_id: ProjectId,
                _metric: &MetricDefinition,
                _version: &MetricVersion,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn list_metric_definitions(
                &self,
                _project_id: ProjectId,
            ) -> CoreResult<Vec<MetricDefinition>> {
                Ok(Vec::new())
            }

            fn save_dimension_definition(
                &mut self,
                _project_id: ProjectId,
                _dimension: &DimensionDefinition,
            ) -> CoreResult<()> {
                Ok(())
            }

            fn list_dimension_definitions(
                &self,
                _project_id: ProjectId,
            ) -> CoreResult<Vec<DimensionDefinition>> {
                Ok(Vec::new())
            }

            fn save_analysis_run(
                &mut self,
                _run: &AnalysisRun,
                _sql: Option<&crate::domain::AnalysisSql>,
                _results: &[crate::domain::AnalysisResultRow],
                _warnings: &[AnalysisWarning],
            ) -> CoreResult<()> {
                Ok(())
            }

            fn list_analysis_runs(&self, _project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
                Ok(Vec::new())
            }

            fn list_analysis_results(
                &self,
                _analysis_id: crate::domain::AnalysisId,
            ) -> CoreResult<Vec<crate::domain::AnalysisResultRow>> {
                Ok(Vec::new())
            }

            fn get_analysis_sql(
                &self,
                _analysis_id: crate::domain::AnalysisId,
            ) -> CoreResult<Option<crate::domain::AnalysisSql>> {
                Ok(None)
            }

            fn list_analysis_warnings(
                &self,
                _analysis_id: crate::domain::AnalysisId,
            ) -> CoreResult<Vec<AnalysisWarning>> {
                Ok(Vec::new())
            }

            fn save_report_fragment(&mut self, _fragment: &ReportFragment) -> CoreResult<()> {
                Ok(())
            }

            fn list_report_fragments(
                &self,
                _project_id: ProjectId,
            ) -> CoreResult<Vec<ReportFragment>> {
                Ok(Vec::new())
            }
        }

        let service = RelationshipService::new(SuggestRepository);
        let suggestions = service
            .suggest_relationships(ProjectId::new())
            .expect("suggest relationships");

        assert_eq!(suggestions.len(), 2);
        assert!(suggestions.iter().any(|suggestion| {
            suggestion.relationship.left_table == "orders"
                && suggestion.relationship.left_column == "user_id"
                && suggestion.relationship.right_table == "users"
                && suggestion.relationship.right_column == "id"
                && suggestion.relationship.join_type == JoinType::Inner
                && suggestion.relationship.cardinality == JoinCardinality::ManyToOne
                && !suggestion.relationship.confirmed_by_user
        }));
        assert!(suggestions.iter().any(|suggestion| {
            suggestion.relationship.left_table == "orders"
                && suggestion.relationship.left_column == "channel"
                && suggestion.relationship.right_table == "users"
                && suggestion.relationship.right_column == "channel"
        }));
    }

    #[test]
    fn semantic_service_keeps_suggestions_unconfirmed() {
        let mut service = SemanticService::new(FakeRepository::default(), FakeAnalytics::default());
        let suggestions = service
            .list_semantic_suggestions(ProjectId::new(), "events")
            .expect("list suggestions");

        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].suggested_role, SemanticRoleKind::SubjectId);
        assert!(!suggestions[0].confirmed_by_user);
        assert!(suggestions[0].confirmed_role.is_none());
    }

    #[test]
    fn semantic_service_can_confirm_and_reject_roles() {
        let mut service = SemanticService::new(FakeRepository::default(), FakeAnalytics::default());
        service
            .confirm_semantic_role(
                ProjectId::new(),
                "events",
                "user_id",
                SemanticRoleKind::SubjectId,
            )
            .expect("confirm semantic role");
        service
            .reject_semantic_role(ProjectId::new(), "events", "user_id")
            .expect("reject semantic role");
    }

    #[derive(Default)]
    struct MissingSubjectRepository;

    impl AppRepository for MissingSubjectRepository {
        fn initialize_project(
            &mut self,
            _project: &Project,
            _data_file: &ProjectDataFile,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn save_project(&mut self, _project: &Project) -> CoreResult<()> {
            Ok(())
        }

        fn get_project(&self, _id: ProjectId) -> CoreResult<Option<Project>> {
            Ok(None)
        }

        fn get_project_by_root(&self, _root: &Path) -> CoreResult<Option<Project>> {
            Ok(None)
        }

        fn save_data_source(
            &mut self,
            _project_id: ProjectId,
            _source: &DataSource,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn save_table_profile(
            &mut self,
            _project_id: ProjectId,
            _profile: &TableProfile,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_table_profiles(&self, _project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
            Ok(vec![TableProfile {
                table_name: "events".to_owned(),
                estimated_rows: Some(0),
                fields: vec![FieldProfile {
                    name: "created_at".to_owned(),
                    data_type: "TIMESTAMP".to_owned(),
                    null_ratio: Some(0.0),
                    estimated_distinct_count: None,
                    top_values: Vec::new(),
                    semantic_role: Some(SemanticRoleKind::Time),
                }],
            }])
        }

        fn list_semantic_roles(
            &self,
            _project_id: ProjectId,
            _table_name: &str,
        ) -> CoreResult<Vec<SemanticRole>> {
            Ok(Vec::new())
        }

        fn list_semantic_roles_for_project(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<SemanticRole>> {
            Ok(vec![SemanticRole {
                table_name: "events".to_owned(),
                column_name: "created_at".to_owned(),
                role: SemanticRoleKind::Time,
                confirmed_by_user: true,
            }])
        }

        fn upsert_semantic_role(
            &mut self,
            _project_id: ProjectId,
            _role: &SemanticRole,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn clear_semantic_role(
            &mut self,
            _project_id: ProjectId,
            _table_name: &str,
            _column_name: &str,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn save_relationship(
            &mut self,
            _project_id: ProjectId,
            _relationship: &Relationship,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_relationships(&self, _project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
            Ok(Vec::new())
        }

        fn list_templates(&self, _project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>> {
            Ok(Vec::new())
        }

        fn save_metric_definition(
            &mut self,
            _project_id: ProjectId,
            _metric: &MetricDefinition,
            _version: &MetricVersion,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_metric_definitions(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<MetricDefinition>> {
            Ok(Vec::new())
        }

        fn save_dimension_definition(
            &mut self,
            _project_id: ProjectId,
            _dimension: &DimensionDefinition,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_dimension_definitions(
            &self,
            _project_id: ProjectId,
        ) -> CoreResult<Vec<DimensionDefinition>> {
            Ok(Vec::new())
        }

        fn save_analysis_run(
            &mut self,
            _run: &AnalysisRun,
            _sql: Option<&crate::domain::AnalysisSql>,
            _results: &[crate::domain::AnalysisResultRow],
            _warnings: &[AnalysisWarning],
        ) -> CoreResult<()> {
            Ok(())
        }

        fn list_analysis_runs(&self, _project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
            Ok(Vec::new())
        }

        fn list_analysis_results(
            &self,
            _analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Vec<crate::domain::AnalysisResultRow>> {
            Ok(Vec::new())
        }

        fn get_analysis_sql(
            &self,
            _analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Option<crate::domain::AnalysisSql>> {
            Ok(None)
        }

        fn list_analysis_warnings(
            &self,
            _analysis_id: crate::domain::AnalysisId,
        ) -> CoreResult<Vec<AnalysisWarning>> {
            Ok(Vec::new())
        }

        fn save_report_fragment(&mut self, _fragment: &ReportFragment) -> CoreResult<()> {
            Ok(())
        }

        fn list_report_fragments(&self, _project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn ask_service_returns_clarification_for_open_question() {
        let repository = FakeRepository::default();
        let mut service = AskService::with_analytics(repository, FakeLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "please clarify".to_owned())
            .expect("ask should clarify");

        assert!(matches!(outcome, AskResult::Clarification(_)));
    }

    #[test]
    fn ask_service_does_not_treat_current_table_who_is_highest_as_catalog_question() {
        let repository = FakeRepository::default();
        let mut service = AskService::with_analytics(repository, FakeLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "当前表中血压最高的是谁？".to_owned())
            .expect("ask should execute analysis path");

        assert!(matches!(
            outcome,
            AskResult::ExecutionSuccess(_) | AskResult::SqlValidationFailure(_)
        ));
    }

    #[test]
    fn ask_service_does_not_trust_catalog_classification_for_metric_question() {
        #[derive(Default)]
        struct MisclassifiedCatalogLlm;

        impl LlmClient for MisclassifiedCatalogLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "catalog_request".to_owned(),
                    notes: vec!["misclassified".to_owned()],
                })
            }

            fn generate_sql_draft(
                &self,
                _request: crate::sql_first::SqlDraftRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
                Ok(crate::sql_first::SqlDraftResponse {
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn repair_sql_draft(
                &self,
                _request: crate::sql_first::SqlRepairRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
                Ok(crate::sql_first::SqlRepairResponse {
                    repaired: true,
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn verify_query_intent(
                &self,
                _request: crate::sql_first::SqlIntentReviewRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
                Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: true,
                    reason: String::new(),
                    needs_clarification: false,
                    question: String::new(),
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for MisclassifiedCatalogLlm {}

        let repository = FakeRepository::default();
        let mut service = AskService::with_analytics(
            repository,
            MisclassifiedCatalogLlm,
            FakeAnalytics::default(),
        );
        let outcome = service
            .ask_project_question(ProjectId::new(), "谁的血压最高".to_owned())
            .expect("ask should stay on analysis path");

        assert!(matches!(
            outcome,
            AskResult::ExecutionSuccess(_) | AskResult::SqlValidationFailure(_)
        ));
    }

    #[test]
    fn ask_service_still_answers_explicit_catalog_question() {
        #[derive(Default)]
        struct CatalogLlm;

        impl LlmClient for CatalogLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "catalog_request".to_owned(),
                    notes: vec!["catalog".to_owned()],
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for CatalogLlm {}

        let repository = FakeRepository::default();
        let mut service =
            AskService::with_analytics(repository, CatalogLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "当前项目有多少张表？".to_owned())
            .expect("ask should answer catalog question");

        match outcome {
            AskResult::HistoricalExplanation(explanation) => {
                assert_eq!(explanation.reason, "answered directly from project table profiles");
                assert!(explanation.answer.answer_text.contains("当前项目共有"));
            }
            other => panic!("unexpected outcome: {:?}", other),
        }
    }

    #[test]
    fn ask_service_returns_sql_validation_failure_when_sql_repair_fails() {
        #[derive(Default)]
        struct RepairFailureLlm;

        impl LlmClient for RepairFailureLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "analysis".to_owned(),
                    notes: vec![],
                })
            }

            fn generate_sql_draft(
                &self,
                _request: crate::sql_first::SqlDraftRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
                Ok(crate::sql_first::SqlDraftResponse {
                    sql: "select unknown from events".to_owned(),
                })
            }

            fn repair_sql_draft(
                &self,
                _request: crate::sql_first::SqlRepairRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
                Ok(crate::sql_first::SqlRepairResponse {
                    repaired: true,
                    sql: "select missing from events".to_owned(),
                })
            }

            fn verify_query_intent(
                &self,
                _request: crate::sql_first::SqlIntentReviewRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
                Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: false,
                    reason: "跑偏".to_owned(),
                    needs_clarification: false,
                    question: String::new(),
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for RepairFailureLlm {}

        let repository = FakeRepository::default();
        let mut service =
            AskService::with_analytics(repository, RepairFailureLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "show trend".to_owned())
            .expect("ask should fail validation");

        assert!(matches!(outcome, AskResult::SqlValidationFailure(_)));
    }

    #[test]
    fn ask_service_repairs_invalid_sql_before_execution() {
        #[derive(Default)]
        struct RepairSuccessLlm;

        impl LlmClient for RepairSuccessLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "analysis".to_owned(),
                    notes: vec![],
                })
            }

            fn generate_sql_draft(
                &self,
                _request: crate::sql_first::SqlDraftRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
                Ok(crate::sql_first::SqlDraftResponse {
                    sql: "select unknown from events".to_owned(),
                })
            }

            fn repair_sql_draft(
                &self,
                request: crate::sql_first::SqlRepairRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
                assert!(request.previous_sql.contains("unknown"));
                Ok(crate::sql_first::SqlRepairResponse {
                    repaired: true,
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn verify_query_intent(
                &self,
                request: crate::sql_first::SqlIntentReviewRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
                assert!(!request.normalized_plan.scans.is_empty());
                Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: true,
                    reason: String::new(),
                    needs_clarification: false,
                    question: String::new(),
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for RepairSuccessLlm {}

        let repository = FakeRepository::default();
        let mut service =
            AskService::with_analytics(repository, RepairSuccessLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "count events".to_owned())
            .expect("ask should execute after repair");

        match outcome {
            AskResult::ExecutionSuccess(execution) => {
                assert!(execution.sql.contains("count(*)"));
                assert!(execution.answer.answer_text.contains("执行查询"));
            }
            other => panic!("unexpected outcome: {:?}", other),
        }
    }

    #[test]
    fn ask_service_returns_validation_failure_when_intent_verification_rejects() {
        #[derive(Default)]
        struct RejectIntentLlm;

        impl LlmClient for RejectIntentLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "analysis".to_owned(),
                    notes: vec![],
                })
            }

            fn generate_sql_draft(
                &self,
                _request: crate::sql_first::SqlDraftRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
                Ok(crate::sql_first::SqlDraftResponse {
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn repair_sql_draft(
                &self,
                _request: crate::sql_first::SqlRepairRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
                Ok(crate::sql_first::SqlRepairResponse {
                    repaired: true,
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn verify_query_intent(
                &self,
                _request: crate::sql_first::SqlIntentReviewRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
                Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: false,
                    reason: "查询意图不匹配".to_owned(),
                    needs_clarification: false,
                    question: String::new(),
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for RejectIntentLlm {}

        let repository = FakeRepository::default();
        let mut service =
            AskService::with_analytics(repository, RejectIntentLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "count events".to_owned())
            .expect("ask should fail verification");

        assert!(matches!(outcome, AskResult::SqlValidationFailure(_)));
    }

    #[test]
    fn ask_service_executes_valid_sql_and_verification_path() {
        #[derive(Default)]
        struct ValidSqlLlm;

        impl LlmClient for ValidSqlLlm {
            fn classify(
                &self,
                _request: LlmClassifyRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<LlmClassification> {
                Ok(LlmClassification {
                    kind: "analysis".to_owned(),
                    notes: vec![],
                })
            }

            fn generate_sql_draft(
                &self,
                _request: crate::sql_first::SqlDraftRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlDraftResponse> {
                Ok(crate::sql_first::SqlDraftResponse {
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn repair_sql_draft(
                &self,
                _request: crate::sql_first::SqlRepairRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlRepairResponse> {
                Ok(crate::sql_first::SqlRepairResponse {
                    repaired: true,
                    sql: "select count(*) as total from events".to_owned(),
                })
            }

            fn verify_query_intent(
                &self,
                _request: crate::sql_first::SqlIntentReviewRequest,
                _events: &mut dyn FnMut(LlmStreamEvent),
            ) -> CoreResult<crate::sql_first::SqlIntentReviewResponse> {
                Ok(crate::sql_first::SqlIntentReviewResponse {
                    intent_match: true,
                    reason: String::new(),
                    needs_clarification: false,
                    question: String::new(),
                })
            }
        }

        impl crate::ports::SmallModelIntentClient for ValidSqlLlm {}

        let repository = FakeRepository::default();
        let mut service =
            AskService::with_analytics(repository, ValidSqlLlm, FakeAnalytics::default());
        let outcome = service
            .ask_project_question(ProjectId::new(), "count events".to_owned())
            .expect("ask should execute");

        match outcome {
            AskResult::ExecutionSuccess(execution) => {
                assert!(execution.sql.contains("count(*)"));
                assert!(execution.answer.answer_text.contains("执行查询"));
                assert!(
                    execution
                        .answer
                        .conclusion_json
                        .contains("analysis_summary")
                );
            }
            other => panic!("unexpected outcome: {:?}", other),
        }
    }
}
