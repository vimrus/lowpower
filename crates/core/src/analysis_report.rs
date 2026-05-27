use crate::relationship_analyzer::{RelationshipAnalysis, RelationshipAnalysisReport};
use crate::table_analyzer::{ColumnAnalysis, TableAnalysisReport};

pub fn format_analysis_report(
    tables: &[TableAnalysisReport],
    relationships: &RelationshipAnalysisReport,
) -> String {
    let mut out = String::new();

    // ─── Table Analysis ───
    if !tables.is_empty() {
        out.push_str("━━━ 表分析报告 ━━━\n\n");
        for table in tables {
            format_table_section(&mut out, table);
        }
    }

    // ─── Relationship Analysis ───
    if !relationships.suggestions.is_empty() {
        out.push_str("━━━ 关系分析报告 ━━━\n\n");
        for rel in &relationships.suggestions {
            format_relationship_line(&mut out, rel);
        }
    }

    // ─── Items needing attention ───
    let pending_columns: Vec<&ColumnAnalysis> = tables
        .iter()
        .flat_map(|t| t.columns.iter().filter(|c| c.needs_user_input))
        .collect();
    let pending_rels: Vec<&RelationshipAnalysis> = relationships
        .suggestions
        .iter()
        .filter(|r| r.needs_user_input)
        .collect();

    let pending_count = pending_columns.len() + pending_rels.len();
    if pending_count > 0 {
        out.push_str(&format!("\n━━━ 需要确认 ({pending_count}) ━━━\n\n"));
        for col in pending_columns {
            out.push_str(&format!(
                "  🤔 {}.{}: {}\n",
                col.column_name,
                col.role,
                col.user_question.as_deref().unwrap_or("请确认语义角色"),
            ));
        }
        for rel in pending_rels {
            out.push_str(&format!(
                "  🤔 {}.{} ↔ {}.{}: confidence {:.0}%\n",
                rel.left_table,
                rel.left_column,
                rel.right_table,
                rel.right_column,
                rel.confidence * 100.0,
            ));
        }
    }

    out
}

fn format_table_section(out: &mut String, table: &TableAnalysisReport) {
    let rows = table
        .estimated_rows
        .map(|n| n.to_string())
        .unwrap_or_else(|| "?".to_owned());
    out.push_str(&format!(
        "📊 {} ({} 行, {} 字段)\n\n",
        table.table_name,
        rows,
        table.columns.len(),
    ));
    for col in &table.columns {
        let icon = if col.needs_user_input {
            "🤔"
        } else if col.confidence < 0.7 {
            "🟡"
        } else {
            "✅"
        };
        let evidence = if col.evidence.is_empty() {
            String::new()
        } else {
            format!(" — {}", col.evidence.join("; "))
        };
        out.push_str(&format!(
            "  {icon} {:<14} → {:<20} {:.0}%{evidence}\n",
            col.column_name,
            col.role.to_string(),
            col.confidence * 100.0,
        ));
    }
    out.push('\n');
}

fn format_relationship_line(out: &mut String, rel: &RelationshipAnalysis) {
    let icon = if rel.needs_user_input { "🟡" } else { "✅" };
    let cardinality = match rel.cardinality {
        crate::domain::JoinCardinality::OneToOne => "1:1",
        crate::domain::JoinCardinality::OneToMany => "1:N",
        crate::domain::JoinCardinality::ManyToOne => "N:1",
        crate::domain::JoinCardinality::ManyToMany => "N:M",
    };
    out.push_str(&format!(
        "  {icon} {}.{} → {}.{}  ({cardinality}, {:.0}%)\n",
        rel.left_table,
        rel.left_column,
        rel.right_table,
        rel.right_column,
        rel.confidence * 100.0,
    ));
    if !rel.evidence.is_empty() {
        out.push_str(&format!("     依据: {}\n", rel.evidence.join("; ")));
    }
    out.push('\n');
}
