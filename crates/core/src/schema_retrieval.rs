use std::collections::{BTreeMap, BTreeSet};

use crate::domain::{
    FieldProfile, ReducedSchema, Relationship, SchemaEmbedding, SchemaEmbeddingType, TableProfile,
};

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a < f32::EPSILON || norm_b < f32::EPSILON {
        0.0
    } else {
        dot / (norm_a * norm_b)
    }
}

pub fn retrieve_top_k(
    question_embedding: &[f32],
    stored_embeddings: &[SchemaEmbedding],
    top_k: usize,
) -> Vec<usize> {
    let mut scored: Vec<(usize, f32)> = stored_embeddings
        .iter()
        .enumerate()
        .map(|(i, emb)| (i, cosine_similarity(question_embedding, &emb.vector)))
        .collect();
    scored.sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(top_k).map(|(i, _)| i).collect()
}

pub fn fk_expand_schema(
    top_tables: &BTreeSet<String>,
    all_relationships: &[Relationship],
) -> Vec<Relationship> {
    all_relationships
        .iter()
        .filter(|rel| top_tables.contains(&rel.left_table) || top_tables.contains(&rel.right_table))
        .cloned()
        .collect()
}

pub fn build_reduced_schema(
    top_indices: &[usize],
    stored_embeddings: &[SchemaEmbedding],
    catalog: &[TableProfile],
    relationships: &[Relationship],
) -> ReducedSchema {
    // Phase 1: collect table-level and column-level hits separately
    let mut table_hits = BTreeSet::new();
    // table_name -> set of matched column names
    let mut column_hits: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for idx in top_indices {
        let emb = &stored_embeddings[*idx];
        match emb.embedding_type {
            SchemaEmbeddingType::Table => {
                // Table-First: whole table matched, keep all columns
                table_hits.insert(extract_table_name_from_embedding(&emb.embedding_text));
            }
            SchemaEmbeddingType::Field => {
                if let Some((table_name, column_name)) = extract_field_parts(&emb.embedding_text) {
                    column_hits
                        .entry(table_name)
                        .or_default()
                        .insert(column_name);
                }
            }
        }
    }

    // All tables involved (from both table-level and column-level hits)
    let all_tables: BTreeSet<String> = table_hits
        .iter()
        .chain(column_hits.keys())
        .cloned()
        .collect();

    // Phase 2: FK expansion
    let expanded_relationships = fk_expand_schema(&all_tables, relationships);

    // Collect FK column names per table
    let mut fk_columns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut fk_expanded_columns = Vec::new();
    for rel in &expanded_relationships {
        fk_expanded_columns.push(format!("{}.{}", rel.left_table, rel.left_column));
        fk_expanded_columns.push(format!("{}.{}", rel.right_table, rel.right_column));
        fk_columns
            .entry(rel.left_table.clone())
            .or_default()
            .insert(rel.left_column.clone());
        fk_columns
            .entry(rel.right_table.clone())
            .or_default()
            .insert(rel.right_column.clone());
    }
    fk_expanded_columns.sort();
    fk_expanded_columns.dedup();

    // Phase 3: build reduced catalog
    let reduced_catalog: Vec<TableProfile> = catalog
        .iter()
        .filter(|t| all_tables.contains(&t.table_name))
        .map(|t| {
            // If table was hit at table level (Table-First) → keep all columns
            if table_hits.contains(&t.table_name) {
                return t.clone();
            }
            // Column-First: only keep matched columns + FK columns
            let keep_columns: Option<&BTreeSet<String>> = column_hits.get(&t.table_name);
            let fk_cols: Option<&BTreeSet<String>> = fk_columns.get(&t.table_name);
            let filtered_fields: Vec<FieldProfile> = t
                .fields
                .iter()
                .filter(|f| {
                    keep_columns.is_some_and(|cols| cols.contains(&f.name))
                        || fk_cols.is_some_and(|cols| cols.contains(&f.name))
                })
                .cloned()
                .collect();
            TableProfile {
                table_name: t.table_name.clone(),
                estimated_rows: t.estimated_rows,
                fields: filtered_fields,
            }
        })
        .collect();

    ReducedSchema {
        catalog: reduced_catalog,
        relationships: expanded_relationships,
        fk_expanded_columns,
    }
}

fn extract_table_name_from_embedding(embedding_text: &str) -> String {
    // "table orders" → "orders"
    embedding_text
        .strip_prefix("table ")
        .unwrap_or(embedding_text)
        .to_owned()
}

fn extract_field_parts(embedding_text: &str) -> Option<(String, String)> {
    // "field users email VARCHAR" → ("users", "email")
    let remainder = embedding_text.strip_prefix("field ")?;
    let mut parts = remainder.splitn(3, ' ');
    let table = parts.next()?.to_owned();
    let column = parts.next()?.to_owned();
    Some((table, column))
}

pub fn render_catalog_text(catalog: &[TableProfile], relationships: &[Relationship]) -> String {
    let mut output = String::new();
    for table in catalog {
        output.push_str("CREATE TABLE ");
        output.push_str(&table.table_name);
        output.push_str(" (\n");
        for (i, field) in table.fields.iter().enumerate() {
            output.push_str("  ");
            output.push_str(&field.name);
            output.push(' ');
            output.push_str(&field.data_type);
            if i + 1 < table.fields.len() {
                output.push(',');
            }
            output.push('\n');
        }
        output.push_str(");\n\n");
    }
    if !relationships.is_empty() {
        output.push_str("-- relationships\n");
        for relationship in relationships {
            output.push_str("-- ");
            output.push_str(&relationship.left_table);
            output.push('.');
            output.push_str(&relationship.left_column);
            output.push_str(" -> ");
            output.push_str(&relationship.right_table);
            output.push('.');
            output.push_str(&relationship.right_column);
            if !relationship.confirmed_by_user {
                output.push_str(" (unconfirmed)");
            }
            output.push('\n');
        }
        output.push('\n');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{FieldProfile, Relationship, RelationshipId};
    use crate::domain::{JoinCardinality, JoinType};
    use uuid::Uuid;

    #[test]
    fn cosine_identical_vectors_are_1() {
        let v = vec![1.0, 2.0, 3.0];
        let score = cosine_similarity(&v, &v);
        assert!((score - 1.0).abs() < 0.001);
    }

    #[test]
    fn cosine_orthogonal_vectors_are_0() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        let score = cosine_similarity(&a, &b);
        assert!(score.abs() < 0.001);
    }

    #[test]
    fn retrieve_top_k_returns_highest_scores() {
        let query = vec![1.0, 0.0, 0.0];
        let stored = vec![
            SchemaEmbedding {
                embedding_key: "t:orders".to_owned(),
                embedding_text: "orders".to_owned(),
                vector: vec![1.0, 0.0, 0.0],
                embedding_type: SchemaEmbeddingType::Table,
            },
            SchemaEmbedding {
                embedding_key: "t:users".to_owned(),
                embedding_text: "users".to_owned(),
                vector: vec![0.0, 1.0, 0.0],
                embedding_type: SchemaEmbeddingType::Table,
            },
        ];
        let indices = retrieve_top_k(&query, &stored, 1);
        assert_eq!(indices, vec![0]);
    }

    #[test]
    fn fk_expand_includes_connected_relationships() {
        let tables = BTreeSet::from(["orders".to_owned()]);
        let relationships = vec![make_rel("orders", "user_id", "users", "id")];
        let expanded = fk_expand_schema(&tables, &relationships);
        assert_eq!(expanded.len(), 1);
    }

    #[test]
    fn fk_expand_excludes_unrelated() {
        let tables = BTreeSet::from(["orders".to_owned()]);
        let relationships = vec![make_rel("products", "id", "inventory", "product_id")];
        let expanded = fk_expand_schema(&tables, &relationships);
        assert!(expanded.is_empty());
    }

    #[test]
    fn render_catalog_text_includes_tables_and_relationships() {
        let catalog = vec![TableProfile {
            table_name: "users".to_owned(),
            estimated_rows: None,
            fields: vec![FieldProfile {
                name: "id".to_owned(),
                data_type: "BIGINT".to_owned(),
                null_ratio: None,
                estimated_distinct_count: None,
                top_values: vec![],
                semantic_role: None,
            }],
        }];
        let relationships = vec![make_rel("users", "id", "orders", "user_id")];
        let text = render_catalog_text(&catalog, &relationships);
        assert!(text.contains("CREATE TABLE users ("));
        assert!(text.contains("  id BIGINT"));
        assert!(text.contains("users.id -> orders.user_id"));
    }

    fn make_rel(
        left_table: &str,
        left_column: &str,
        right_table: &str,
        right_column: &str,
    ) -> Relationship {
        Relationship {
            id: RelationshipId::from_uuid(Uuid::new_v4()),
            name: format!("{left_table}.{left_column} -> {right_table}.{right_column}"),
            left_table: left_table.to_owned(),
            left_column: left_column.to_owned(),
            right_table: right_table.to_owned(),
            right_column: right_column.to_owned(),
            join_type: JoinType::Left,
            cardinality: JoinCardinality::ManyToOne,
            confirmed_by_user: true,
        }
    }
}
