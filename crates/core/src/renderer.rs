use serde_json::Value;

use crate::agent::AgentResponse;
use crate::domain::{
    AnalysisPlan, AnalysisResultRow, AnalysisRun, AskAnswer, TemplateAnalysisPlan,
};
use crate::ports::LlmSummary;

#[cfg(test)]
use crate::domain::{
    AnalysisId, AnalysisIntent, AnalysisSpec, AnalysisStatus, LanguageMode, ProjectId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredAnswer {
    pub summary: String,
    pub facts: Vec<String>,
    pub assumptions: Vec<String>,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

pub fn render_structured_answer(answer: &StructuredAnswer) -> String {
    let mut output = String::new();

    let summary = answer.summary.trim();
    if summary.is_empty() {
        output.push_str("已生成结构化结论。");
    } else {
        output.push_str(summary);
    }

    append_section(&mut output, "要点", &answer.facts);
    append_section(&mut output, "假设", &answer.assumptions);
    append_section(&mut output, "警告", &answer.warnings);
    append_section(&mut output, "下一步", &answer.next_steps);

    output
}

#[allow(dead_code)]
pub fn render_agent_response(response: &AgentResponse) -> String {
    render_structured_answer(&StructuredAnswer {
        summary: response.summary.clone(),
        facts: response.facts.clone(),
        assumptions: response.assumptions.clone(),
        warnings: response.warnings.clone(),
        next_steps: response.next_steps.clone(),
    })
}

#[allow(dead_code)]
pub fn render_summary(response: &LlmSummary) -> String {
    match structured_answer_from_json(&response.conclusion_json) {
        Some(answer) => render_structured_answer(&answer),
        None => response.answer_text.clone(),
    }
}

#[allow(deprecated)]
#[allow(dead_code)]
pub fn render_ask_response(response: &LlmSummary) -> String {
    render_summary(response)
}

#[allow(dead_code)]
pub fn render_template_execution_answer(
    question: &str,
    plan: &AnalysisPlan,
    template_plan: &TemplateAnalysisPlan,
    run: &AnalysisRun,
    rows: &[AnalysisResultRow],
) -> AskAnswer {
    let row_count = rows.len();
    let summary = if row_count == 0 {
        format!(
            "已执行 {} 分析，但未返回结果。",
            template_plan.analysis_kind
        )
    } else {
        format!(
            "已执行 {} 分析，返回 {} 行结果。",
            template_plan.analysis_kind, row_count
        )
    };
    let facts = vec![
        format!("analysis_id={}", run.id),
        format!("analysis_kind={}", template_plan.analysis_kind),
        format!("intent={}", plan.intent),
        format!("row_count={row_count}"),
    ];
    let assumptions = if template_plan.warnings.is_empty() {
        vec!["deterministic template execution".to_owned()]
    } else {
        template_plan.warnings.clone()
    };
    let warnings = if row_count == 0 {
        vec!["query returned no rows".to_owned()]
    } else {
        Vec::new()
    };
    let next_steps = if row_count == 0 {
        vec![
            "check the selected table and filters".to_owned(),
            "confirm whether a different metric or time grain is needed".to_owned(),
        ]
    } else {
        vec![
            "review the rendered rows and compare them against the question".to_owned(),
            "refine the metric or dimension if the result is too broad".to_owned(),
        ]
    };
    let structured = StructuredAnswer {
        summary,
        facts: facts.clone(),
        assumptions: assumptions.clone(),
        warnings: warnings.clone(),
        next_steps: next_steps.clone(),
    };
    let conclusion_json = serde_json::json!({
        "answer_type": "template_execution",
        "question": question,
        "intent": plan.intent.to_string(),
        "analysis_id": run.id.to_string(),
        "analysis_kind": template_plan.analysis_kind.to_string(),
        "row_count": row_count,
        "summary": structured.summary,
        "facts": facts,
        "assumptions": assumptions,
        "warnings": warnings,
        "next_steps": next_steps,
        "analysis_status": "completed",
    })
    .to_string();

    AskAnswer {
        answer_text: render_structured_answer(&structured),
        conclusion_json,
    }
}

fn append_section(output: &mut String, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }

    output.push('\n');
    output.push_str(title);
    output.push('\n');
    for item in items {
        output.push_str("- ");
        output.push_str(item.trim());
        output.push('\n');
    }
}

#[allow(dead_code)]
fn structured_answer_from_json(conclusion_json: &str) -> Option<StructuredAnswer> {
    let value: Value = serde_json::from_str(conclusion_json).ok()?;
    let summary = value
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let facts = string_array(value.get("facts"))?;
    let assumptions = string_array(value.get("assumptions")).unwrap_or_default();
    let warnings = string_array(value.get("warnings")).unwrap_or_default();
    let next_steps = string_array(value.get("next_steps")).unwrap_or_default();

    if summary.trim().is_empty()
        && facts.is_empty()
        && assumptions.is_empty()
        && warnings.is_empty()
        && next_steps.is_empty()
    {
        return None;
    }

    Some(StructuredAnswer {
        summary,
        facts,
        assumptions,
        warnings,
        next_steps,
    })
}

#[allow(dead_code)]
fn string_array(value: Option<&Value>) -> Option<Vec<String>> {
    let value = value?;
    let items = value.as_array()?;
    Some(
        items
            .iter()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::TemplateAnalysisKind;
    use uuid::Uuid;

    #[test]
    fn renders_structured_answer_sections() {
        let rendered = render_structured_answer(&StructuredAnswer {
            summary: "已完成分析".to_owned(),
            facts: vec!["row_count=12".to_owned()],
            assumptions: vec!["deterministic template execution".to_owned()],
            warnings: vec!["check filters".to_owned()],
            next_steps: vec!["review rows".to_owned()],
        });

        assert!(rendered.contains("已完成分析"));
        assert!(rendered.contains("要点"));
        assert!(rendered.contains("下一步"));
    }

    #[test]
    fn renders_ask_response_from_structured_json() {
        let rendered = render_summary(&crate::ports::LlmSummary {
            answer_text: "fallback".to_owned(),
            conclusion_json: serde_json::json!({
                "summary": "项目状态正常",
                "facts": ["table=events"],
                "assumptions": ["no missing data"],
                "warnings": ["none"],
                "next_steps": ["keep tracking"]
            })
            .to_string(),
        });

        assert!(rendered.contains("项目状态正常"));
        assert!(rendered.contains("table=events"));
        assert!(rendered.contains("keep tracking"));
    }

    #[test]
    fn falls_back_to_answer_text_for_unstructured_json() {
        let rendered = render_summary(&crate::ports::LlmSummary {
            answer_text: "raw answer".to_owned(),
            conclusion_json: "{\"facts\":[]}".to_owned(),
        });

        assert_eq!(rendered, "raw answer");
    }

    #[test]
    fn renders_template_execution_answer_from_structure() {
        let plan = AnalysisPlan {
            id: AnalysisId::new(),
            question: "why did users drop".to_owned(),
            language: LanguageMode::Bilingual,
            status: AnalysisStatus::Completed,
            intent: AnalysisIntent::Trend,
            clarifying_questions: Vec::new(),
            analysis_spec: AnalysisSpec::default(),
            generated_sql: None,
            expected_chart: None,
            risk_notes: Vec::new(),
        };
        let template_plan = TemplateAnalysisPlan {
            analysis_kind: TemplateAnalysisKind::Trend,
            table_name: Some("events".to_owned()),
            metric_key: Some("event_count".to_owned()),
            dimension_key: None,
            subject_id_column: None,
            time_column: Some("created_at".to_owned()),
            behavior_column: None,
            funnel_steps: Vec::new(),
            cohort_value: None,
            return_value: None,
            retention_days: None,
            max_window_days: None,
            grain: None,
            limit: None,
            warnings: vec!["read only".to_owned()],
            sql: None,
        };
        let run = AnalysisRun {
            id: AnalysisId::new(),
            project_id: ProjectId::new(),
            session_id: Some(Uuid::nil()),
            analysis_type: TemplateAnalysisKind::Trend,
            question: None,
            status: AnalysisStatus::Completed,
            plan_json: "{}".to_owned(),
            result_summary_json: None,
            created_at: None,
        };
        let answer = render_template_execution_answer(
            "why did users drop",
            &plan,
            &template_plan,
            &run,
            &[AnalysisResultRow {
                analysis_id: run.id,
                row_index: 0,
                row_json: "{\"bucket\":\"2026-01-01\",\"value\":\"10\"}".to_owned(),
            }],
        );

        assert!(answer.answer_text.contains("返回 1 行结果"));
        assert!(
            answer
                .conclusion_json
                .contains("\"answer_type\":\"template_execution\"")
        );
    }
}
