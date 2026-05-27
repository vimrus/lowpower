use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::domain::{FieldProfile, JoinCardinality, JoinType, Relationship, TableProfile};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SqlDraftRequest {
    pub question: String,
    pub catalog: Vec<TableProfile>,
    pub relationships: Vec<Relationship>,
    pub rules: Vec<String>,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlDraftResponse {
    pub sql: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SqlRepairRequest {
    pub question: String,
    pub previous_sql: String,
    pub errors: Vec<SqlValidationError>,
    pub catalog: Vec<TableProfile>,
    pub relationships: Vec<Relationship>,
    pub rules: Vec<String>,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlRepairResponse {
    pub repaired: bool,
    pub sql: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SqlIntentReviewRequest {
    pub question: String,
    pub sql: Option<String>,
    pub catalog: Vec<TableProfile>,
    pub relationships: Vec<Relationship>,
    pub normalized_plan: NormalizedQueryPlan,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlIntentReviewResponse {
    pub intent_match: bool,
    pub reason: String,
    pub needs_clarification: bool,
    pub question: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct NormalizedQueryPlan {
    pub scans: Vec<NormalizedScan>,
    pub joins: Vec<NormalizedJoin>,
    pub filters: Vec<NormalizedFilter>,
    pub aggregations: Vec<NormalizedAggregation>,
    pub groupings: Vec<NormalizedGrouping>,
    pub orderings: Vec<NormalizedOrdering>,
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedScan {
    pub table: String,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedJoin {
    pub join_type: JoinType,
    pub table: String,
    pub alias: Option<String>,
    pub conditions: Vec<String>,
    pub relationship: Option<String>,
    pub cardinality: Option<JoinCardinality>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryFilterSource {
    Where,
    Having,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedFilter {
    pub source: QueryFilterSource,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedAggregation {
    pub function: String,
    pub target: String,
    pub distinct: bool,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedGrouping {
    pub expression: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedOrdering {
    pub expression: String,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SqlValidationErrorKind {
    SyntaxError,
    UnsupportedSql,
    UnknownTable,
    UnknownColumn,
    InvalidJoinPath,
    InvalidAggregation,
    TypeMismatch,
    IntentMismatch,
    ClarificationRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{message}")]
pub struct SqlValidationError {
    pub kind: SqlValidationErrorKind,
    pub message: String,
    pub table: Option<String>,
    pub column: Option<String>,
    pub suggestions: Vec<String>,
    pub clause: Option<String>,
}

impl SqlValidationError {
    fn new(kind: SqlValidationErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            table: None,
            column: None,
            suggestions: Vec::new(),
            clause: None,
        }
    }

    fn with_table(mut self, table: impl Into<String>) -> Self {
        self.table = Some(table.into());
        self
    }

    fn with_column(mut self, column: impl Into<String>) -> Self {
        self.column = Some(column.into());
        self
    }

    fn with_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.suggestions = suggestions;
        self
    }

    fn with_clause(mut self, clause: impl Into<String>) -> Self {
        self.clause = Some(clause.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlQueryInspection {
    pub normalized_sql: String,
    pub plan: NormalizedQueryPlan,
    pub warnings: Vec<String>,
    pub output_columns: Vec<String>,
}

pub struct SqlQueryInspector;

impl SqlQueryInspector {
    pub fn inspect(
        sql: &str,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> Result<SqlQueryInspection, Vec<SqlValidationError>> {
        let tokens = tokenize(sql);
        if tokens.is_empty() {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "sql is empty",
            )]);
        }

        if contains_forbidden_keyword(
            &tokens,
            &["insert", "update", "delete", "create", "drop", "alter"],
        ) {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "only read-only select queries are allowed",
            )]);
        }
        if contains_forbidden_keyword(&tokens, &["union", "intersect", "except"]) {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "set operations are not allowed in v1",
            )]);
        }
        if contains_forbidden_keyword(&tokens, &["over"]) {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "window functions are not allowed in v1",
            )]);
        }

        let mut warnings = Vec::new();
        let mut catalog = CatalogIndex::from_catalog(catalog, relationships);
        let (cte_defs, main_tokens) = split_with_clause(&tokens)?;
        let has_ctes = !cte_defs.is_empty();
        for cte in &cte_defs {
            let cte_sql = render_tokens(&cte.body_tokens);
            let cte_inspection = Self::inspect(&cte_sql, &catalog.to_profiles(), relationships)?;
            catalog = catalog.with_synthetic_table(&cte.name, &cte_inspection.output_columns);
            warnings.extend(cte_inspection.warnings);
        }

        let normalized_sql = render_tokens(&main_tokens);
        let inspected = inspect_select_query(&main_tokens, &catalog, relationships)?;
        warnings.extend(inspected.warnings);
        Ok(SqlQueryInspection {
            normalized_sql: if has_ctes {
                render_tokens(&tokens)
            } else {
                normalized_sql.clone()
            },
            plan: inspected.plan,
            warnings,
            output_columns: inspected.output_columns,
        })
    }

    pub fn summarize(
        sql: &str,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> Result<NormalizedQueryPlan, Vec<SqlValidationError>> {
        Self::inspect(sql, catalog, relationships).map(|inspection| inspection.plan)
    }
}

#[derive(Debug, Clone)]
struct CteDef {
    name: String,
    body_tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Number(String),
    StringLiteral(String),
    Symbol(char),
    Operator(String),
}

impl Token {
    fn is_word(&self, expected: &str) -> bool {
        matches!(self, Token::Word(value) if value.eq_ignore_ascii_case(expected))
    }
}

fn inspect_select_query(
    tokens: &[Token],
    catalog: &CatalogIndex,
    _relationships: &[Relationship],
) -> Result<SqlQueryInspection, Vec<SqlValidationError>> {
    let select_index = tokens
        .iter()
        .position(|token| token.is_word("select"))
        .ok_or_else(|| {
            vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "expected select statement",
            )]
        })?;
    if select_index != 0 {
        return Err(vec![SqlValidationError::new(
            SqlValidationErrorKind::UnsupportedSql,
            "only a single SQL statement is allowed",
        )]);
    }

    let clause_index = find_clause_positions(tokens)?;
    let from_index = clause_index.from.ok_or_else(|| {
        vec![SqlValidationError::new(
            SqlValidationErrorKind::SyntaxError,
            "from clause is required",
        )]
    })?;

    let select_tokens = trim_distinct(&tokens[select_index + 1..from_index]);
    let from_end = clause_index
        .where_
        .or(clause_index.group_by)
        .or(clause_index.having)
        .or(clause_index.order_by)
        .or(clause_index.limit)
        .unwrap_or(tokens.len());
    let from_tokens = &tokens[from_index + 1..from_end];
    let where_tokens = clause_index.where_.map(|index| {
        &tokens[index + 1
            ..clause_index
                .group_by
                .or(clause_index.having)
                .or(clause_index.order_by)
                .or(clause_index.limit)
                .unwrap_or(tokens.len())]
    });
    let group_tokens = clause_index.group_by.map(|index| {
        &tokens[index + 2
            ..clause_index
                .having
                .or(clause_index.order_by)
                .or(clause_index.limit)
                .unwrap_or(tokens.len())]
    });
    let having_tokens = clause_index.having.map(|index| {
        &tokens[index + 1
            ..clause_index
                .order_by
                .or(clause_index.limit)
                .unwrap_or(tokens.len())]
    });
    let order_tokens = clause_index
        .order_by
        .map(|index| &tokens[index + 2..clause_index.limit.unwrap_or(tokens.len())]);
    let limit_tokens = clause_index.limit.map(|index| &tokens[index + 1..]);

    let mut warnings = Vec::new();
    let from = parse_from_clause(from_tokens, catalog)?;
    warnings.extend(from.warnings.clone());
    let table_lookup = from.table_alias_lookup();
    let select_aliases = collect_select_aliases(select_tokens);

    let mut plan = NormalizedQueryPlan::default();
    plan.scans.push(NormalizedScan {
        table: from.base.table.clone(),
        alias: from.base.alias.clone(),
    });
    for join in &from.joins {
        plan.joins.push(NormalizedJoin {
            join_type: join.join_type,
            table: join.table.clone(),
            alias: join.alias.clone(),
            conditions: join
                .conditions
                .iter()
                .map(|tokens| render_tokens(tokens))
                .collect(),
            relationship: join.relationship.clone(),
            cardinality: join.cardinality,
        });
    }

    let projection_info = parse_projections(select_tokens, &from, catalog)?;
    let mut aggregations = Vec::new();
    for projection in &projection_info.projections {
        if let Some(agg) = projection.aggregation.clone() {
            aggregations.push(agg);
        }
    }
    plan.aggregations = aggregations;

    if let Some(where_tokens) = where_tokens {
        let expression = render_tokens(where_tokens);
        plan.filters.push(NormalizedFilter {
            source: QueryFilterSource::Where,
            expression: expression.clone(),
        });
        warnings.extend(validate_comparisons(
            where_tokens,
            &table_lookup,
            catalog,
            &select_aliases,
            "where",
        )?);
    }

    if let Some(having_tokens) = having_tokens {
        let expression = render_tokens(having_tokens);
        plan.filters.push(NormalizedFilter {
            source: QueryFilterSource::Having,
            expression: expression.clone(),
        });
        warnings.extend(validate_comparisons(
            having_tokens,
            &table_lookup,
            catalog,
            &select_aliases,
            "having",
        )?);
    }

    if let Some(group_tokens) = group_tokens {
        let groups = split_top_level_commas(group_tokens);
        for group in groups {
            plan.groupings.push(NormalizedGrouping {
                expression: render_tokens(group),
            });
        }
    }

    if let Some(order_tokens) = order_tokens {
        let orders = split_top_level_commas(order_tokens);
        for order in orders {
            let (expression, direction) = parse_order_item(order, &select_aliases)?;
            plan.orderings.push(NormalizedOrdering {
                expression,
                direction,
            });
        }
    }

    if let Some(limit_tokens) = limit_tokens {
        if limit_tokens.len() != 1 {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "limit must be a single integer literal",
            )]);
        }
        match &limit_tokens[0] {
            Token::Number(value) => {
                let value = value.parse::<u64>().map_err(|_| {
                    vec![SqlValidationError::new(
                        SqlValidationErrorKind::SyntaxError,
                        "limit is not a valid integer",
                    )]
                })?;
                plan.limit = Some(value);
            }
            _ => {
                return Err(vec![SqlValidationError::new(
                    SqlValidationErrorKind::SyntaxError,
                    "limit must be an integer literal",
                )]);
            }
        }
    }

    validate_projection_semantics(
        &projection_info,
        group_tokens,
        &select_aliases,
        catalog,
        &table_lookup,
    )?;

    let output_columns = projection_info
        .projections
        .iter()
        .flat_map(|projection| projection.output_columns.clone())
        .collect();

    Ok(SqlQueryInspection {
        normalized_sql: render_tokens(tokens),
        plan,
        warnings,
        output_columns,
    })
}

#[derive(Debug, Clone)]
struct ParsedFrom {
    base: TableRef,
    joins: Vec<JoinSpec>,
    warnings: Vec<String>,
}

impl ParsedFrom {
    fn table_alias_lookup(&self) -> AliasLookup {
        let mut lookup = AliasLookup::default();
        lookup.insert(self.base.alias_key(), self.base.table.clone());
        lookup.insert(self.base.table_key(), self.base.table.clone());
        for join in &self.joins {
            lookup.insert(join.alias_key(), join.table.clone());
            lookup.insert(join.table_key(), join.table.clone());
        }
        lookup
    }
}

#[derive(Debug, Clone)]
struct TableRef {
    table: String,
    alias: Option<String>,
}

impl TableRef {
    fn alias_key(&self) -> String {
        self.alias
            .as_ref()
            .map(|value| normalize_name(value))
            .unwrap_or_else(|| normalize_name(&self.table))
    }

    fn table_key(&self) -> String {
        normalize_name(&self.table)
    }
}

#[derive(Debug, Clone)]
struct JoinSpec {
    join_type: JoinType,
    table: String,
    alias: Option<String>,
    conditions: Vec<Vec<Token>>,
    relationship: Option<String>,
    cardinality: Option<JoinCardinality>,
}

impl JoinSpec {
    fn alias_key(&self) -> String {
        self.alias
            .as_ref()
            .map(|value| normalize_name(value))
            .unwrap_or_else(|| normalize_name(&self.table))
    }

    fn table_key(&self) -> String {
        normalize_name(&self.table)
    }
}

#[derive(Debug, Clone)]
struct ProjectionInfo {
    projections: Vec<ProjectionSpec>,
}

#[derive(Debug, Clone)]
struct ProjectionSpec {
    tokens: Vec<Token>,
    aggregation: Option<NormalizedAggregation>,
    output_columns: Vec<String>,
}

#[derive(Debug, Default, Clone)]
struct ClausePositions {
    from: Option<usize>,
    where_: Option<usize>,
    group_by: Option<usize>,
    having: Option<usize>,
    order_by: Option<usize>,
    limit: Option<usize>,
}

fn parse_from_clause(
    tokens: &[Token],
    catalog: &CatalogIndex,
) -> Result<ParsedFrom, Vec<SqlValidationError>> {
    if tokens.is_empty() {
        return Err(vec![SqlValidationError::new(
            SqlValidationErrorKind::SyntaxError,
            "from clause is empty",
        )]);
    }
    let mut index = 0;
    let base = parse_table_ref(tokens, &mut index)?;
    let mut joins = Vec::new();
    let mut warnings = Vec::new();
    let mut lookup = AliasLookup::default();
    lookup.insert(base.alias_key(), base.table.clone());
    lookup.insert(base.table_key(), base.table.clone());
    while index < tokens.len() {
        let join_type = parse_join_type(tokens, &mut index)?;
        expect_word(tokens, &mut index, "join")?;
        let table_ref = parse_table_ref(tokens, &mut index)?;
        expect_word(tokens, &mut index, "on")?;
        let condition_tokens = collect_join_conditions(tokens, &mut index);
        if condition_tokens.is_empty() {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "join on clause is empty",
            )]);
        }
        let mut join_lookup = lookup.clone();
        join_lookup.insert(table_ref.alias_key(), table_ref.table.clone());
        join_lookup.insert(table_ref.table_key(), table_ref.table.clone());
        let (relationship, cardinality, join_warnings) =
            validate_join_path(&join_lookup, &condition_tokens, catalog)?;
        warnings.extend(join_warnings);
        joins.push(JoinSpec {
            join_type,
            table: table_ref.table,
            alias: table_ref.alias,
            conditions: split_top_level_by_word(&condition_tokens, "and"),
            relationship,
            cardinality,
        });
        if let Some(join) = joins.last() {
            lookup.insert(join.alias_key(), join.table.clone());
            lookup.insert(join.table_key(), join.table.clone());
        }
    }

    Ok(ParsedFrom {
        base,
        joins,
        warnings,
    })
}

fn parse_table_ref(
    tokens: &[Token],
    index: &mut usize,
) -> Result<TableRef, Vec<SqlValidationError>> {
    let table = match tokens.get(*index) {
        Some(Token::Word(value)) => {
            *index += 1;
            value.clone()
        }
        Some(Token::Symbol('(')) => {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "subqueries in from clause are not supported in v1",
            )]);
        }
        _ => {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "expected table name",
            )]);
        }
    };
    let alias = if matches!(tokens.get(*index), Some(Token::Word(value)) if value.eq_ignore_ascii_case("as"))
    {
        *index += 1;
        Some(expect_identifier(tokens, index)?)
    } else if matches!(tokens.get(*index), Some(Token::Word(_)))
        && !matches!(tokens.get(*index), Some(Token::Word(value)) if is_sql_keyword(value))
    {
        Some(expect_identifier(tokens, index)?)
    } else {
        None
    };
    Ok(TableRef { table, alias })
}

fn parse_join_type(
    tokens: &[Token],
    index: &mut usize,
) -> Result<JoinType, Vec<SqlValidationError>> {
    if matches!(tokens.get(*index), Some(Token::Word(value)) if value.eq_ignore_ascii_case("left"))
    {
        *index += 1;
        return Ok(JoinType::Left);
    }
    if matches!(tokens.get(*index), Some(Token::Word(value)) if value.eq_ignore_ascii_case("inner"))
    {
        *index += 1;
        return Ok(JoinType::Inner);
    }
    Ok(JoinType::Inner)
}

fn collect_join_conditions(tokens: &[Token], index: &mut usize) -> Vec<Token> {
    let start = *index;
    let mut depth = 0usize;
    while *index < tokens.len() {
        match &tokens[*index] {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Token::Word(value) if depth == 0 && is_join_keyword(value) => break,
            Token::Word(value) if depth == 0 && is_clause_keyword(value) => break,
            _ => {}
        }
        *index += 1;
    }
    tokens[start..*index].to_vec()
}

fn validate_join_path(
    lookup: &AliasLookup,
    conditions: &[Token],
    catalog: &CatalogIndex,
) -> Result<(Option<String>, Option<JoinCardinality>, Vec<String>), Vec<SqlValidationError>> {
    let conjuncts = split_top_level_by_word(conditions, "and");
    if conjuncts.is_empty() {
        return Err(vec![SqlValidationError::new(
            SqlValidationErrorKind::UnsupportedSql,
            "join conditions must use equality predicates",
        )]);
    }

    let mut matched_relationship: Option<&Relationship> = None;
    for conjunct in conjuncts {
        let pair_tokens = split_expression_comparison(&conjunct).ok_or_else(|| {
            vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "join condition must be a simple equality",
            )]
        })?;
        if pair_tokens.1 != "=" {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::UnsupportedSql,
                "join conditions must use equality predicates",
            )]);
        }
        let left_ref = extract_column_ref(pair_tokens.0)?;
        let right_ref = extract_column_ref(pair_tokens.2)?;

        let left_table = resolve_table_name(lookup, &left_ref.0).ok_or_else(|| {
            vec![SqlValidationError::new(
                SqlValidationErrorKind::UnknownTable,
                "join references an unknown table alias",
            )]
        })?;
        let right_table = resolve_table_name(lookup, &right_ref.0).ok_or_else(|| {
            vec![SqlValidationError::new(
                SqlValidationErrorKind::UnknownTable,
                "join references an unknown table alias",
            )]
        })?;
        if catalog.field_type(&left_table, &left_ref.1).is_none() {
            return Err(vec![
                SqlValidationError::new(
                    SqlValidationErrorKind::UnknownColumn,
                    format!("column `{}` not found in table `{left_table}`", left_ref.1),
                )
                .with_table(left_table.clone())
                .with_column(left_ref.1.clone())
                .with_suggestions(catalog.column_candidates(&left_table, &left_ref.1)),
            ]);
        }
        if catalog.field_type(&right_table, &right_ref.1).is_none() {
            return Err(vec![
                SqlValidationError::new(
                    SqlValidationErrorKind::UnknownColumn,
                    format!(
                        "column `{}` not found in table `{right_table}`",
                        right_ref.1
                    ),
                )
                .with_table(right_table.clone())
                .with_column(right_ref.1.clone())
                .with_suggestions(catalog.column_candidates(&right_table, &right_ref.1)),
            ]);
        }

        let mut candidate = None;
        for relationship in &catalog.relationships {
            if relationship.confirmed_by_user
                && relationship_matches(
                    relationship,
                    &left_table,
                    &left_ref.1,
                    &right_table,
                    &right_ref.1,
                )
            {
                candidate = Some(relationship);
                break;
            }
            if relationship.confirmed_by_user
                && relationship_matches(
                    relationship,
                    &right_table,
                    &right_ref.1,
                    &left_table,
                    &left_ref.1,
                )
            {
                candidate = Some(relationship);
                break;
            }
        }
        if candidate.is_none() {
            let mut unconfirmed = None;
            for relationship in &catalog.relationships {
                if relationship_matches(
                    relationship,
                    &left_table,
                    &left_ref.1,
                    &right_table,
                    &right_ref.1,
                ) || relationship_matches(
                    relationship,
                    &right_table,
                    &right_ref.1,
                    &left_table,
                    &left_ref.1,
                ) {
                    unconfirmed = Some(relationship);
                    break;
                }
            }
            if let Some(relationship) = unconfirmed {
                return Err(vec![
                    SqlValidationError::new(
                        SqlValidationErrorKind::ClarificationRequired,
                        format!(
                            "relationship `{}` is present but not confirmed",
                            relationship.name
                        ),
                    )
                    .with_suggestions(vec![relationship.name.clone()]),
                ]);
            }
            let suggestions = catalog
                .relationships
                .iter()
                .filter(|relationship| {
                    relationship.left_table.eq_ignore_ascii_case(&left_table)
                        && relationship.right_table.eq_ignore_ascii_case(&right_table)
                        || relationship.left_table.eq_ignore_ascii_case(&right_table)
                            && relationship.right_table.eq_ignore_ascii_case(&left_table)
                })
                .map(|relationship| relationship.name.clone())
                .collect::<Vec<_>>();
            return Err(vec![
                SqlValidationError::new(
                    SqlValidationErrorKind::InvalidJoinPath,
                    "join condition does not match any confirmed relationship",
                )
                .with_suggestions(suggestions),
            ]);
        }
        matched_relationship = candidate;
    }

    let relationship = matched_relationship.ok_or_else(|| {
        vec![SqlValidationError::new(
            SqlValidationErrorKind::InvalidJoinPath,
            "join condition does not match any confirmed relationship",
        )]
    })?;
    let mut warnings = Vec::new();
    if relationship.cardinality == JoinCardinality::ManyToMany {
        warnings.push(format!(
            "join `{}` is many-to-many and may duplicate rows",
            relationship.name
        ));
    }
    Ok((
        Some(relationship.name.clone()),
        Some(relationship.cardinality),
        warnings,
    ))
}

fn relationship_matches(
    relationship: &Relationship,
    left_table: &str,
    left_column: &str,
    right_table: &str,
    right_column: &str,
) -> bool {
    relationship.left_table.eq_ignore_ascii_case(left_table)
        && relationship.left_column.eq_ignore_ascii_case(left_column)
        && relationship.right_table.eq_ignore_ascii_case(right_table)
        && relationship.right_column.eq_ignore_ascii_case(right_column)
}

fn extract_column_ref(tokens: &[Token]) -> Result<(String, String), Vec<SqlValidationError>> {
    let mut parts = Vec::new();
    for token in tokens {
        match token {
            Token::Word(value) => parts.push(value.clone()),
            Token::Symbol('.') => {}
            Token::StringLiteral(_) | Token::Number(_) | Token::Operator(_) => {}
            Token::Symbol('*') => parts.push("*".to_owned()),
            _ => {}
        }
    }
    if parts.len() == 1 {
        return Ok(("".to_owned(), parts[0].clone()));
    }
    if parts.len() == 2 {
        return Ok((parts[0].clone(), parts[1].clone()));
    }
    Err(vec![SqlValidationError::new(
        SqlValidationErrorKind::UnsupportedSql,
        "only simple column references are supported in join conditions",
    )])
}

fn resolve_table_name(lookup: &AliasLookup, alias: &str) -> Option<String> {
    if alias.is_empty() {
        return None;
    }
    lookup.get(alias).cloned()
}

fn parse_projections(
    select_tokens: &[Token],
    from: &ParsedFrom,
    catalog: &CatalogIndex,
) -> Result<ProjectionInfo, Vec<SqlValidationError>> {
    let mut tokens = select_tokens.to_vec();
    if tokens
        .first()
        .is_some_and(|token| token.is_word("distinct"))
    {
        tokens.remove(0);
    }
    let items = split_top_level_commas(&tokens);
    let mut projections = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        let mut aggregation = None;
        let mut output_columns = Vec::new();
        if let Some((alias, expr)) = extract_alias(&item) {
            if let Some(agg) = detect_aggregation(expr) {
                aggregation = Some(NormalizedAggregation {
                    function: agg.function,
                    target: agg.target,
                    distinct: agg.distinct,
                    alias: Some(alias.clone()),
                });
            }
            output_columns.push(alias);
        } else if let Some(agg) = detect_aggregation(&item) {
            let function = agg.function.clone();
            aggregation = Some(NormalizedAggregation {
                function: agg.function,
                target: agg.target,
                distinct: agg.distinct,
                alias: None,
            });
            output_columns.push(format!("{}_{}", function, index + 1));
        } else if is_star_projection(&item) {
            let table_name = star_table_name(&item);
            if let Some(table_name) = table_name {
                let fields = catalog.fields_for_table(&table_name).ok_or_else(|| {
                    vec![SqlValidationError::new(
                        SqlValidationErrorKind::UnknownTable,
                        format!("table `{table_name}` not found"),
                    )]
                })?;
                output_columns.extend(fields.into_iter().map(|field| field.name));
            } else {
                if from.joins.is_empty() {
                    let fields = catalog.fields_for_table(&from.base.table).ok_or_else(|| {
                        vec![SqlValidationError::new(
                            SqlValidationErrorKind::UnknownTable,
                            format!("table `{}` not found", from.base.table),
                        )]
                    })?;
                    output_columns.extend(fields.into_iter().map(|field| field.name));
                } else {
                    return Err(vec![SqlValidationError::new(
                        SqlValidationErrorKind::UnsupportedSql,
                        "select * over joined tables is not supported in v1",
                    )]);
                }
            }
        } else {
            output_columns.push(infer_projection_name(&item, index));
        }
        projections.push(ProjectionSpec {
            tokens: item.to_vec(),
            aggregation,
            output_columns,
        });
    }

    Ok(ProjectionInfo { projections })
}

fn validate_projection_semantics(
    projections: &ProjectionInfo,
    group_tokens: Option<&[Token]>,
    select_aliases: &BTreeSet<String>,
    catalog: &CatalogIndex,
    table_lookup: &AliasLookup,
) -> Result<(), Vec<SqlValidationError>> {
    let has_aggregate = projections
        .projections
        .iter()
        .any(|projection| projection.aggregation.is_some());
    let has_group_by = group_tokens.is_some_and(|tokens| !tokens.is_empty());
    if has_aggregate {
        let mut non_aggregated = Vec::new();
        for projection in &projections.projections {
            let expr_tokens = projection_expression_tokens(&projection.tokens);
            if projection.aggregation.is_none() && !is_constant_projection(expr_tokens) {
                non_aggregated.push(render_tokens(expr_tokens));
            }
        }
        if !non_aggregated.is_empty() && !has_group_by {
            return Err(vec![
                SqlValidationError::new(
                    SqlValidationErrorKind::InvalidAggregation,
                    "aggregate queries with non-aggregated projections require group by",
                )
                .with_suggestions(non_aggregated),
            ]);
        }
    }

    if let Some(group_tokens) = group_tokens {
        let groups = split_top_level_commas(group_tokens);
        let group_set = groups
            .iter()
            .map(|group| normalize_expression(&render_tokens(group)))
            .collect::<BTreeSet<_>>();
        for projection in &projections.projections {
            let expr_tokens = projection_expression_tokens(&projection.tokens);
            if projection.aggregation.is_some() {
                continue;
            }
            if is_constant_projection(expr_tokens) {
                continue;
            }
            let normalized = normalize_expression(&render_tokens(expr_tokens));
            if !group_set.contains(&normalized) {
                let alias = projection_alias(&projection.tokens);
                if alias.as_ref().is_some_and(|alias| group_set.contains(&normalize_expression(alias)))
                    || projection
                        .tokens
                        .iter()
                        .any(|token| matches!(token, Token::Word(value) if select_aliases.contains(&normalize_name(value))))
                {
                    continue;
                }
                return Err(vec![
                    SqlValidationError::new(
                        SqlValidationErrorKind::InvalidAggregation,
                        "non-aggregated select item must appear in group by",
                    )
                    .with_clause("group by")
                    .with_suggestions(vec![render_tokens(&projection.tokens)]),
                ]);
            }
        }
    }

    validate_columns_in_projections(projections, catalog, table_lookup, select_aliases)
}

fn validate_columns_in_projections(
    projections: &ProjectionInfo,
    catalog: &CatalogIndex,
    table_lookup: &AliasLookup,
    select_aliases: &BTreeSet<String>,
) -> Result<(), Vec<SqlValidationError>> {
    for projection in &projections.projections {
        let expr_tokens = projection_expression_tokens(&projection.tokens);
        for column in extract_referenced_columns(expr_tokens) {
            resolve_column(&column, catalog, table_lookup, select_aliases)
                .map_err(|error| vec![error])?;
        }
    }
    Ok(())
}

fn validate_comparisons(
    tokens: &[Token],
    table_lookup: &AliasLookup,
    catalog: &CatalogIndex,
    select_aliases: &BTreeSet<String>,
    clause: &str,
) -> Result<Vec<String>, Vec<SqlValidationError>> {
    for conjunct in split_top_level_by_word(tokens, "and") {
        if let Some((left, op, right)) = split_expression_comparison(&conjunct) {
            let left_type = infer_expression_type(left, catalog, table_lookup, select_aliases)?;
            let right_type = infer_expression_type(right, catalog, table_lookup, select_aliases)?;
            if let (Some(left_type), Some(right_type)) = (left_type, right_type) {
                if !types_compatible(&left_type, &right_type) {
                    return Err(vec![
                        SqlValidationError::new(
                            SqlValidationErrorKind::TypeMismatch,
                            format!(
                                "{clause} comparison `{}` is not type compatible",
                                render_tokens(&conjunct)
                            ),
                        )
                        .with_clause(clause)
                        .with_suggestions(vec![format!(
                            "{} {} {}",
                            render_tokens(left),
                            op,
                            render_tokens(right)
                        )]),
                    ]);
                }
            }
        }
    }
    Ok(Vec::new())
}

fn parse_order_item(
    tokens: &[Token],
    select_aliases: &BTreeSet<String>,
) -> Result<(String, SortDirection), Vec<SqlValidationError>> {
    let mut direction = SortDirection::Asc;
    let mut expr_tokens = tokens.to_vec();
    if expr_tokens
        .last()
        .is_some_and(|token| token.is_word("desc"))
    {
        expr_tokens.pop();
        direction = SortDirection::Desc;
    } else if expr_tokens.last().is_some_and(|token| token.is_word("asc")) {
        expr_tokens.pop();
    }
    if expr_tokens.len() == 1 {
        if let Token::Word(value) = &expr_tokens[0] {
            if select_aliases.contains(&normalize_name(value)) {
                return Ok((value.clone(), direction));
            }
        }
    }
    Ok((render_tokens(&expr_tokens), direction))
}

fn split_with_clause(
    tokens: &[Token],
) -> Result<(Vec<CteDef>, Vec<Token>), Vec<SqlValidationError>> {
    if !tokens.first().is_some_and(|token| token.is_word("with")) {
        return Ok((Vec::new(), tokens.to_vec()));
    }
    let mut index = 1;
    let mut ctes = Vec::new();
    loop {
        let name = expect_identifier(tokens, &mut index)?;
        expect_word(tokens, &mut index, "as")?;
        if !matches!(tokens.get(index), Some(Token::Symbol('('))) {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "cte body must be enclosed in parentheses",
            )]);
        }
        index += 1;
        let start = index;
        let mut depth = 1usize;
        while index < tokens.len() {
            match tokens[index] {
                Token::Symbol('(') => depth += 1,
                Token::Symbol(')') => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            index += 1;
        }
        if depth != 0 {
            return Err(vec![SqlValidationError::new(
                SqlValidationErrorKind::SyntaxError,
                "cte body is not balanced",
            )]);
        }
        let body_tokens = tokens[start..index].to_vec();
        ctes.push(CteDef { name, body_tokens });
        index += 1;
        if matches!(tokens.get(index), Some(Token::Symbol(','))) {
            index += 1;
            continue;
        }
        break;
    }
    Ok((ctes, tokens[index..].to_vec()))
}

fn find_clause_positions(tokens: &[Token]) -> Result<ClausePositions, Vec<SqlValidationError>> {
    let mut positions = ClausePositions::default();
    let mut depth = 0usize;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            Token::Word(value) if depth == 0 => {
                if value.eq_ignore_ascii_case("from") && positions.from.is_none() {
                    positions.from = Some(index);
                } else if value.eq_ignore_ascii_case("where") && positions.where_.is_none() {
                    positions.where_ = Some(index);
                } else if value.eq_ignore_ascii_case("group")
                    && matches!(tokens.get(index + 1), Some(Token::Word(next)) if next.eq_ignore_ascii_case("by"))
                    && positions.group_by.is_none()
                {
                    positions.group_by = Some(index);
                } else if value.eq_ignore_ascii_case("having") && positions.having.is_none() {
                    positions.having = Some(index);
                } else if value.eq_ignore_ascii_case("order")
                    && matches!(tokens.get(index + 1), Some(Token::Word(next)) if next.eq_ignore_ascii_case("by"))
                    && positions.order_by.is_none()
                {
                    positions.order_by = Some(index);
                } else if value.eq_ignore_ascii_case("limit") && positions.limit.is_none() {
                    positions.limit = Some(index);
                } else if value.eq_ignore_ascii_case("select") && index != 0 {
                    return Err(vec![SqlValidationError::new(
                        SqlValidationErrorKind::UnsupportedSql,
                        "nested select statements outside with clauses are not supported in v1",
                    )]);
                }
            }
            _ => {}
        }
        index += 1;
    }
    Ok(positions)
}

fn split_top_level_commas(tokens: &[Token]) -> Vec<&[Token]> {
    split_on_token(
        tokens,
        |token, depth| matches!(token, Token::Symbol(',') if depth == 0),
    )
}

fn split_top_level_by_word(tokens: &[Token], word: &str) -> Vec<Vec<Token>> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            Token::Word(value) if depth == 0 && value.eq_ignore_ascii_case(word) => {
                parts.push(tokens[start..index].to_vec());
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    parts.push(tokens[start..].to_vec());
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

fn split_expression_comparison(tokens: &[Token]) -> Option<(&[Token], &str, &[Token])> {
    let mut depth = 0usize;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            Token::Operator(value)
                if depth == 0
                    && ["=", ">", "<", ">=", "<=", "!=", "<>"]
                        .iter()
                        .any(|op| *op == value) =>
            {
                return Some((&tokens[..index], value.as_str(), &tokens[index + 1..]));
            }
            Token::Symbol('=') if depth == 0 => {
                return Some((&tokens[..index], "=", &tokens[index + 1..]));
            }
            Token::Symbol('>') if depth == 0 => {
                return Some((&tokens[..index], ">", &tokens[index + 1..]));
            }
            Token::Symbol('<') if depth == 0 => {
                return Some((&tokens[..index], "<", &tokens[index + 1..]));
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn collect_select_aliases(tokens: &[Token]) -> BTreeSet<String> {
    let mut aliases = BTreeSet::new();
    for item in split_top_level_commas(tokens) {
        if let Some((alias, _)) = extract_alias(item) {
            aliases.insert(normalize_name(&alias));
        }
    }
    aliases
}

fn extract_alias(tokens: &[Token]) -> Option<(String, &[Token])> {
    let mut depth = 0usize;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            Token::Word(value) if depth == 0 && value.eq_ignore_ascii_case("as") => {
                let alias = tokens.get(index + 1)?;
                if let Token::Word(alias) = alias {
                    return Some((alias.clone(), &tokens[..index]));
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn detect_aggregation(tokens: &[Token]) -> Option<AggregationInfo> {
    let allowed = ["count", "sum", "avg", "min", "max"];
    let mut index = 0usize;
    while index + 1 < tokens.len() {
        if let Token::Word(value) = &tokens[index] {
            if allowed.iter().any(|name| value.eq_ignore_ascii_case(name))
                && matches!(tokens.get(index + 1), Some(Token::Symbol('(')))
            {
                let mut depth = 1usize;
                let mut end = index + 2;
                while end < tokens.len() {
                    match tokens[end] {
                        Token::Symbol('(') => depth += 1,
                        Token::Symbol(')') => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    end += 1;
                }
                let target = if end > index + 2 {
                    render_tokens(&tokens[index + 2..end])
                } else {
                    "*".to_owned()
                };
                let distinct = target.eq_ignore_ascii_case("distinct *")
                    || tokens
                        .get(index + 2)
                        .is_some_and(|token| token.is_word("distinct"));
                return Some(AggregationInfo {
                    function: value.to_lowercase(),
                    target,
                    distinct,
                });
            }
        }
        index += 1;
    }
    None
}

#[derive(Debug, Clone)]
struct AggregationInfo {
    function: String,
    target: String,
    distinct: bool,
}

fn is_star_projection(tokens: &[Token]) -> bool {
    matches!(tokens, [Token::Symbol('*')])
        || matches!(
            tokens,
            [Token::Word(_), Token::Symbol('.'), Token::Symbol('*')]
        )
}

fn star_table_name(tokens: &[Token]) -> Option<String> {
    if matches!(
        tokens,
        [Token::Word(_), Token::Symbol('.'), Token::Symbol('*')]
    ) {
        if let Token::Word(table) = &tokens[0] {
            return Some(table.clone());
        }
    }
    None
}

fn infer_projection_name(tokens: &[Token], index: usize) -> String {
    if let Some((alias, _)) = extract_alias(tokens) {
        return alias;
    }
    for window in tokens.windows(3) {
        if let [Token::Word(_table), Token::Symbol('.'), Token::Word(column)] = window {
            return column.clone();
        }
    }
    for token in tokens.iter().rev() {
        if let Token::Word(value) = token {
            if !is_sql_keyword(value) {
                return value.clone();
            }
        }
    }
    format!("expr_{}", index + 1)
}

fn is_constant_projection(tokens: &[Token]) -> bool {
    tokens.iter().all(|token| {
        matches!(
            token,
            Token::Number(_)
                | Token::StringLiteral(_)
                | Token::Operator(_)
                | Token::Symbol('(')
                | Token::Symbol(')')
                | Token::Symbol(',')
                | Token::Symbol('*')
        ) || token.is_word("null")
            || token.is_word("true")
            || token.is_word("false")
    })
}

fn projection_alias(tokens: &[Token]) -> Option<String> {
    extract_alias(tokens).map(|(alias, _)| alias)
}

fn projection_expression_tokens(tokens: &[Token]) -> &[Token] {
    extract_alias(tokens)
        .map(|(_, expr)| expr)
        .unwrap_or(tokens)
}

fn extract_referenced_columns(tokens: &[Token]) -> Vec<ColumnRef> {
    let mut refs = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        if let Some(ref_value) = read_column_reference(tokens, &mut index) {
            refs.push(ref_value);
            continue;
        }
        index += 1;
    }
    refs
}

fn read_column_reference(tokens: &[Token], index: &mut usize) -> Option<ColumnRef> {
    let start = *index;
    if let Some(Token::Word(table_or_column)) = tokens.get(*index) {
        if matches!(tokens.get(*index + 1), Some(Token::Symbol('.'))) {
            if let Some(Token::Word(column)) = tokens.get(*index + 2) {
                *index += 3;
                return Some(ColumnRef {
                    table: Some(table_or_column.clone()),
                    column: column.clone(),
                });
            }
        } else if !is_sql_keyword(table_or_column)
            && !matches!(tokens.get(*index + 1), Some(Token::Symbol('(')))
        {
            *index += 1;
            return Some(ColumnRef {
                table: None,
                column: table_or_column.clone(),
            });
        }
    }
    *index = start;
    None
}

#[derive(Debug, Clone)]
struct ColumnRef {
    table: Option<String>,
    column: String,
}

fn resolve_column(
    column: &ColumnRef,
    catalog: &CatalogIndex,
    table_lookup: &AliasLookup,
    select_aliases: &BTreeSet<String>,
) -> Result<(), SqlValidationError> {
    if column.table.is_none() && select_aliases.contains(&normalize_name(&column.column)) {
        return Ok(());
    }
    if let Some(table_alias) = &column.table {
        let table_name = table_lookup.get(table_alias).ok_or_else(|| {
            SqlValidationError::new(
                SqlValidationErrorKind::UnknownTable,
                format!("table `{table_alias}` not found"),
            )
            .with_table(table_alias)
        })?;
        if catalog.field_type(table_name, &column.column).is_none() {
            return Err(SqlValidationError::new(
                SqlValidationErrorKind::UnknownColumn,
                format!(
                    "column `{}` not found in table `{table_name}`",
                    column.column
                ),
            )
            .with_table(table_name.clone())
            .with_column(column.column.clone())
            .with_suggestions(catalog.column_candidates(table_name, &column.column)));
        }
        return Ok(());
    }

    let mut candidates = Vec::new();
    for table_name in table_lookup.values() {
        if catalog.field_type(table_name, &column.column).is_some() {
            candidates.push(table_name.clone());
        }
    }
    candidates.sort();
    candidates.dedup();
    match candidates.len() {
        0 => Err(SqlValidationError::new(
            SqlValidationErrorKind::UnknownColumn,
            format!("column `{}` not found", column.column),
        )
        .with_column(column.column.clone())
        .with_suggestions(catalog.column_candidates_any(&column.column))),
        1 => Ok(()),
        _ => Err(SqlValidationError::new(
            SqlValidationErrorKind::UnknownColumn,
            format!("column `{}` is ambiguous", column.column),
        )
        .with_column(column.column.clone())
        .with_suggestions(candidates)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SqlValueType {
    Integer,
    Float,
    Text,
    Boolean,
    Date,
    DateTime,
    Unknown,
}

fn infer_expression_type(
    tokens: &[Token],
    catalog: &CatalogIndex,
    table_lookup: &AliasLookup,
    select_aliases: &BTreeSet<String>,
) -> Result<Option<SqlValueType>, Vec<SqlValidationError>> {
    if tokens.len() == 1 {
        return Ok(match &tokens[0] {
            Token::Number(value) if value.contains('.') => Some(SqlValueType::Float),
            Token::Number(_) => Some(SqlValueType::Integer),
            Token::StringLiteral(_) => Some(SqlValueType::Text),
            Token::Word(value)
                if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") =>
            {
                Some(SqlValueType::Boolean)
            }
            Token::Word(value) if select_aliases.contains(&normalize_name(value)) => {
                Some(SqlValueType::Unknown)
            }
            Token::Word(value) => {
                let column = ColumnRef {
                    table: None,
                    column: value.clone(),
                };
                let resolved = resolve_column(&column, catalog, table_lookup, select_aliases);
                if resolved.is_ok() {
                    infer_column_type(&column, catalog, table_lookup, select_aliases)
                } else {
                    None
                }
            }
            _ => None,
        });
    }
    if let Some(column) = extract_single_column_ref(tokens) {
        return Ok(infer_column_type(
            &column,
            catalog,
            table_lookup,
            select_aliases,
        ));
    }
    Ok(None)
}

fn infer_column_type(
    column: &ColumnRef,
    catalog: &CatalogIndex,
    table_lookup: &AliasLookup,
    select_aliases: &BTreeSet<String>,
) -> Option<SqlValueType> {
    if let Some(table_alias) = &column.table {
        let table_name = table_lookup.get(table_alias)?;
        let data_type = catalog.field_type(table_name, &column.column)?;
        return Some(parse_sql_type(data_type));
    }
    if select_aliases.contains(&normalize_name(&column.column)) {
        return Some(SqlValueType::Unknown);
    }
    let mut candidates = Vec::new();
    for table_name in table_lookup.values() {
        if let Some(data_type) = catalog.field_type(table_name, &column.column) {
            candidates.push(parse_sql_type(data_type));
        }
    }
    candidates.into_iter().next()
}

fn extract_single_column_ref(tokens: &[Token]) -> Option<ColumnRef> {
    if tokens.len() == 1 {
        if let Token::Word(column) = &tokens[0] {
            return Some(ColumnRef {
                table: None,
                column: column.clone(),
            });
        }
    }
    if tokens.len() == 3 {
        if let (Token::Word(table), Token::Symbol('.'), Token::Word(column)) =
            (&tokens[0], &tokens[1], &tokens[2])
        {
            return Some(ColumnRef {
                table: Some(table.clone()),
                column: column.clone(),
            });
        }
    }
    None
}

fn parse_sql_type(data_type: &str) -> SqlValueType {
    let normalized = data_type.to_ascii_lowercase();
    if normalized.contains("int") {
        SqlValueType::Integer
    } else if normalized.contains("double")
        || normalized.contains("float")
        || normalized.contains("real")
        || normalized.contains("decimal")
        || normalized.contains("numeric")
    {
        SqlValueType::Float
    } else if normalized.contains("bool") {
        SqlValueType::Boolean
    } else if normalized.contains("date") && normalized.contains("time") {
        SqlValueType::DateTime
    } else if normalized.contains("date") {
        SqlValueType::Date
    } else if normalized.contains("char")
        || normalized.contains("text")
        || normalized.contains("string")
        || normalized.contains("varchar")
    {
        SqlValueType::Text
    } else {
        SqlValueType::Unknown
    }
}

fn types_compatible(left: &SqlValueType, right: &SqlValueType) -> bool {
    matches!(
        (left, right),
        (SqlValueType::Unknown, _)
            | (_, SqlValueType::Unknown)
            | (SqlValueType::Integer, SqlValueType::Integer)
            | (SqlValueType::Integer, SqlValueType::Float)
            | (SqlValueType::Float, SqlValueType::Integer)
            | (SqlValueType::Float, SqlValueType::Float)
            | (SqlValueType::Text, SqlValueType::Text)
            | (SqlValueType::Boolean, SqlValueType::Boolean)
            | (SqlValueType::Date, SqlValueType::Date)
            | (SqlValueType::DateTime, SqlValueType::DateTime)
    )
}

fn normalize_expression(value: &str) -> String {
    value
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn contains_forbidden_keyword(tokens: &[Token], keywords: &[&str]) -> bool {
    tokens.iter().any(|token| match token {
        Token::Word(value) => keywords
            .iter()
            .any(|keyword| value.eq_ignore_ascii_case(keyword)),
        _ => false,
    })
}

fn is_sql_keyword(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "select"
            | "from"
            | "where"
            | "group"
            | "by"
            | "having"
            | "order"
            | "limit"
            | "join"
            | "left"
            | "inner"
            | "right"
            | "full"
            | "cross"
            | "as"
            | "on"
            | "and"
            | "or"
            | "not"
            | "distinct"
            | "case"
            | "when"
            | "then"
            | "else"
            | "end"
            | "with"
            | "true"
            | "false"
            | "null"
            | "asc"
            | "desc"
    )
}

fn is_join_keyword(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "join" | "left" | "inner"
    )
}

fn is_clause_keyword(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "from" | "where" | "group" | "having" | "order" | "limit"
    )
}

fn normalize_name(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

fn tokenize(sql: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = sql.chars().peekable();
    while let Some(ch) = chars.peek().copied() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '\'' {
            chars.next();
            let mut literal = String::new();
            while let Some(next) = chars.next() {
                if next == '\'' {
                    if matches!(chars.peek(), Some('\'')) {
                        literal.push('\'');
                        chars.next();
                        continue;
                    }
                    break;
                }
                literal.push(next);
            }
            tokens.push(Token::StringLiteral(format!("'{}'", literal)));
            continue;
        }
        if ch == '"' || ch == '`' {
            let quote = ch;
            chars.next();
            let mut literal = String::new();
            while let Some(next) = chars.next() {
                if next == quote {
                    break;
                }
                literal.push(next);
            }
            tokens.push(Token::Word(literal));
            continue;
        }
        if ch.is_ascii_digit() {
            let mut value = String::new();
            while let Some(next) = chars.peek().copied() {
                if next.is_ascii_digit() || next == '.' {
                    value.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(Token::Number(value));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut value = String::new();
            while let Some(next) = chars.peek().copied() {
                if next.is_ascii_alphanumeric() || next == '_' || next == '$' {
                    value.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(Token::Word(value.to_ascii_lowercase()));
            continue;
        }
        let mut two_char = String::new();
        two_char.push(ch);
        if let Some(next) = chars.clone().nth(1) {
            two_char.push(next);
        }
        if matches!(two_char.as_str(), ">=" | "<=" | "<>" | "!=") {
            chars.next();
            chars.next();
            tokens.push(Token::Operator(two_char));
            continue;
        }
        chars.next();
        match ch {
            '(' | ')' | ',' | '.' | '*' | '+' | '-' | '/' | '=' | '>' | '<' | ';' => {
                tokens.push(Token::Symbol(ch))
            }
            _ => {}
        }
    }
    tokens
}

fn render_tokens(tokens: &[Token]) -> String {
    let mut output = String::new();
    for (index, token) in tokens.iter().enumerate() {
        let text = match token {
            Token::Word(value)
            | Token::Number(value)
            | Token::StringLiteral(value)
            | Token::Operator(value) => value.as_str().to_owned(),
            Token::Symbol(value) => value.to_string(),
        };
        if index > 0 && needs_space(Some(&tokens[index - 1]), token) {
            output.push(' ');
        }
        output.push_str(&text);
    }
    output
}

fn needs_space(previous: Option<&Token>, current: &Token) -> bool {
    match (previous, current) {
        (None, _) => false,
        (Some(Token::Symbol('(')), _) => false,
        (Some(Token::Symbol('.')), _) => false,
        (_, Token::Symbol(')')) => false,
        (_, Token::Symbol(',')) => false,
        (_, Token::Symbol('.')) => false,
        (_, Token::Symbol(';')) => false,
        (_, Token::Symbol('(')) => true,
        (Some(Token::Symbol(',')), _) => true,
        (Some(Token::Symbol(op)), _) if matches!(op, '=' | '>' | '<' | '+' | '-' | '*' | '/') => {
            true
        }
        (_, Token::Symbol(op)) if matches!(op, '=' | '>' | '<' | '+' | '-' | '*' | '/') => true,
        _ => true,
    }
}

fn split_on_token<F>(tokens: &[Token], mut predicate: F) -> Vec<&[Token]>
where
    F: FnMut(&Token, usize) -> bool,
{
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ => {}
        }
        if predicate(token, depth) {
            parts.push(&tokens[start..index]);
            start = index + 1;
        }
    }
    parts.push(&tokens[start..]);
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

fn expect_identifier(
    tokens: &[Token],
    index: &mut usize,
) -> Result<String, Vec<SqlValidationError>> {
    match tokens.get(*index) {
        Some(Token::Word(value)) => {
            *index += 1;
            Ok(value.clone())
        }
        _ => Err(vec![SqlValidationError::new(
            SqlValidationErrorKind::SyntaxError,
            "expected identifier",
        )]),
    }
}

fn expect_word(
    tokens: &[Token],
    index: &mut usize,
    expected: &str,
) -> Result<(), Vec<SqlValidationError>> {
    match tokens.get(*index) {
        Some(Token::Word(value)) if value.eq_ignore_ascii_case(expected) => {
            *index += 1;
            Ok(())
        }
        _ => Err(vec![SqlValidationError::new(
            SqlValidationErrorKind::SyntaxError,
            format!("expected `{expected}`"),
        )]),
    }
}

#[derive(Debug, Clone, Default)]
struct AliasLookup {
    inner: BTreeMap<String, String>,
}

impl AliasLookup {
    fn insert(&mut self, alias: String, table: String) {
        self.inner.insert(alias, table);
    }

    fn get(&self, alias: &str) -> Option<&String> {
        self.inner.get(&normalize_name(alias))
    }

    fn values(&self) -> impl Iterator<Item = &String> {
        self.inner.values()
    }
}

#[derive(Debug, Clone)]
struct CatalogIndex {
    tables: BTreeMap<String, TableCatalog>,
    relationships: Vec<Relationship>,
}

impl CatalogIndex {
    fn from_catalog(catalog: &[TableProfile], relationships: &[Relationship]) -> Self {
        let mut tables = BTreeMap::new();
        for table in catalog {
            tables.insert(
                normalize_name(&table.table_name),
                TableCatalog {
                    name: table.table_name.clone(),
                    fields: table
                        .fields
                        .iter()
                        .map(|field| (normalize_name(&field.name), field.clone()))
                        .collect(),
                },
            );
        }
        Self {
            tables,
            relationships: relationships.to_vec(),
        }
    }

    fn with_synthetic_table(&self, table_name: &str, output_columns: &[String]) -> Self {
        let mut next = self.clone();
        next.tables.insert(
            normalize_name(table_name),
            TableCatalog {
                name: table_name.to_owned(),
                fields: output_columns
                    .iter()
                    .map(|column| {
                        (
                            normalize_name(column),
                            FieldProfile {
                                name: column.clone(),
                                data_type: "unknown".to_owned(),
                                null_ratio: None,
                                estimated_distinct_count: None,
                                top_values: Vec::new(),
                                semantic_role: None,
                            },
                        )
                    })
                    .collect(),
            },
        );
        next
    }

    fn to_profiles(&self) -> Vec<TableProfile> {
        self.tables
            .values()
            .map(|table| TableProfile {
                table_name: table.name.clone(),
                estimated_rows: None,
                fields: table.fields.values().cloned().collect(),
            })
            .collect()
    }

    fn field_type(&self, table_name: &str, column: &str) -> Option<&str> {
        let table = self.tables.get(&normalize_name(table_name))?;
        table
            .fields
            .get(&normalize_name(column))
            .map(|field| field.data_type.as_str())
    }

    fn fields_for_table(&self, table_name: &str) -> Option<Vec<FieldProfile>> {
        self.tables
            .get(&normalize_name(table_name))
            .map(|table| table.fields.values().cloned().collect())
    }

    fn column_candidates(&self, table_name: &str, column: &str) -> Vec<String> {
        self.tables
            .get(&normalize_name(table_name))
            .map(|table| {
                table
                    .fields
                    .values()
                    .filter(|field| field.name.contains(column) || column.contains(&field.name))
                    .map(|field| field.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn column_candidates_any(&self, column: &str) -> Vec<String> {
        let mut candidates = Vec::new();
        for table in self.tables.values() {
            for field in table.fields.values() {
                if field.name.contains(column) || column.contains(&field.name) {
                    candidates.push(format!("{}.{}", table.name, field.name));
                }
            }
        }
        candidates
    }
}

#[derive(Debug, Clone)]
struct TableCatalog {
    name: String,
    fields: BTreeMap<String, FieldProfile>,
}

fn trim_distinct(tokens: &[Token]) -> &[Token] {
    if tokens
        .first()
        .is_some_and(|token| token.is_word("distinct"))
    {
        &tokens[1..]
    } else {
        tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::SemanticRoleKind;

    fn catalog() -> Vec<TableProfile> {
        vec![
            TableProfile {
                table_name: "employees".to_owned(),
                estimated_rows: Some(100),
                fields: vec![
                    FieldProfile {
                        name: "id".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(100),
                        top_values: vec![],
                        semantic_role: Some(SemanticRoleKind::SubjectId),
                    },
                    FieldProfile {
                        name: "department_id".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(5),
                        top_values: vec![],
                        semantic_role: None,
                    },
                    FieldProfile {
                        name: "status".to_owned(),
                        data_type: "TEXT".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(3),
                        top_values: vec![],
                        semantic_role: None,
                    },
                ],
            },
            TableProfile {
                table_name: "departments".to_owned(),
                estimated_rows: Some(10),
                fields: vec![
                    FieldProfile {
                        name: "id".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(10),
                        top_values: vec![],
                        semantic_role: None,
                    },
                    FieldProfile {
                        name: "name".to_owned(),
                        data_type: "TEXT".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(10),
                        top_values: vec![],
                        semantic_role: Some(SemanticRoleKind::CategoricalDimension),
                    },
                ],
            },
            TableProfile {
                table_name: "checkups".to_owned(),
                estimated_rows: Some(1000),
                fields: vec![
                    FieldProfile {
                        name: "id".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(1000),
                        top_values: vec![],
                        semantic_role: None,
                    },
                    FieldProfile {
                        name: "employee_id".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(100),
                        top_values: vec![],
                        semantic_role: None,
                    },
                    FieldProfile {
                        name: "systolic_pressure".to_owned(),
                        data_type: "INTEGER".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(50),
                        top_values: vec![],
                        semantic_role: None,
                    },
                    FieldProfile {
                        name: "created_at".to_owned(),
                        data_type: "TIMESTAMP".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(200),
                        top_values: vec![],
                        semantic_role: None,
                    },
                ],
            },
        ]
    }

    fn relationships() -> Vec<Relationship> {
        vec![
            Relationship {
                id: crate::domain::RelationshipId::new(),
                name: "employees_departments".to_owned(),
                left_table: "employees".to_owned(),
                left_column: "department_id".to_owned(),
                right_table: "departments".to_owned(),
                right_column: "id".to_owned(),
                join_type: JoinType::Inner,
                cardinality: JoinCardinality::ManyToOne,
                confirmed_by_user: true,
            },
            Relationship {
                id: crate::domain::RelationshipId::new(),
                name: "checkups_employees".to_owned(),
                left_table: "checkups".to_owned(),
                left_column: "employee_id".to_owned(),
                right_table: "employees".to_owned(),
                right_column: "id".to_owned(),
                join_type: JoinType::Inner,
                cardinality: JoinCardinality::ManyToOne,
                confirmed_by_user: true,
            },
            Relationship {
                id: crate::domain::RelationshipId::new(),
                name: "employee_status_history".to_owned(),
                left_table: "employees".to_owned(),
                left_column: "status".to_owned(),
                right_table: "checkups".to_owned(),
                right_column: "employee_id".to_owned(),
                join_type: JoinType::Left,
                cardinality: JoinCardinality::ManyToMany,
                confirmed_by_user: true,
            },
            Relationship {
                id: crate::domain::RelationshipId::new(),
                name: "unconfirmed_departments".to_owned(),
                left_table: "checkups".to_owned(),
                left_column: "employee_id".to_owned(),
                right_table: "departments".to_owned(),
                right_column: "id".to_owned(),
                join_type: JoinType::Inner,
                cardinality: JoinCardinality::ManyToOne,
                confirmed_by_user: false,
            },
        ]
    }

    #[test]
    fn dto_round_trip() {
        let request = SqlDraftRequest {
            question: "每个部门血压高的人数".to_owned(),
            catalog: catalog(),
            relationships: relationships(),
            rules: vec!["read only".to_owned()],
            format_round: 0,
        };
        let encoded = serde_json::to_string(&request).expect("serialize");
        let decoded: SqlDraftRequest = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(request, decoded);
    }

    #[test]
    fn inspect_single_table_aggregation() {
        let sql = "SELECT department_id, COUNT(*) AS employee_count FROM employees GROUP BY department_id ORDER BY employee_count DESC LIMIT 10";
        let inspection =
            SqlQueryInspector::inspect(sql, &catalog(), &relationships()).expect("inspection");
        assert_eq!(inspection.plan.scans.len(), 1);
        assert_eq!(inspection.plan.aggregations.len(), 1);
        assert_eq!(inspection.plan.groupings.len(), 1);
        assert_eq!(inspection.plan.orderings.len(), 1);
        assert_eq!(inspection.plan.limit, Some(10));
        assert_eq!(
            inspection.output_columns,
            vec!["department_id".to_owned(), "employee_count".to_owned()]
        );
    }

    #[test]
    fn inspect_multi_table_join() {
        let sql = "SELECT d.name AS department_name, COUNT(*) AS employee_count FROM employees e JOIN departments d ON e.department_id = d.id GROUP BY d.name ORDER BY employee_count DESC";
        let inspection =
            SqlQueryInspector::inspect(sql, &catalog(), &relationships()).expect("inspection");
        assert_eq!(inspection.plan.joins.len(), 1);
        assert!(inspection.warnings.is_empty());
        assert_eq!(
            inspection.plan.joins[0].relationship.as_deref(),
            Some("employees_departments")
        );
    }

    #[test]
    fn rejects_union_and_window_functions() {
        let union_sql = "SELECT id FROM employees UNION SELECT id FROM departments";
        let union_error = SqlQueryInspector::inspect(union_sql, &catalog(), &relationships())
            .expect_err("union should be rejected");
        assert_eq!(union_error[0].kind, SqlValidationErrorKind::UnsupportedSql);

        let window_sql = "SELECT COUNT(*) OVER () FROM employees";
        let window_error = SqlQueryInspector::inspect(window_sql, &catalog(), &relationships())
            .expect_err("window function should be rejected");
        assert_eq!(window_error[0].kind, SqlValidationErrorKind::UnsupportedSql);
    }

    #[test]
    fn rejects_unknown_table_and_column() {
        let sql = "SELECT missing_column FROM missing_table";
        let error = SqlQueryInspector::inspect(sql, &catalog(), &relationships())
            .expect_err("should reject unknown table");
        assert!(matches!(
            error[0].kind,
            SqlValidationErrorKind::UnknownTable | SqlValidationErrorKind::UnknownColumn
        ));
    }

    #[test]
    fn rejects_invalid_group_by() {
        let sql = "SELECT department_id, status, COUNT(*) AS employee_count FROM employees GROUP BY department_id";
        let error = SqlQueryInspector::inspect(sql, &catalog(), &relationships())
            .expect_err("should reject invalid group by");
        assert_eq!(error[0].kind, SqlValidationErrorKind::InvalidAggregation);
    }

    #[test]
    fn rejects_unconfirmed_join_path() {
        let sql = "SELECT d.name FROM checkups c JOIN departments d ON c.employee_id = d.id";
        let error = SqlQueryInspector::inspect(sql, &catalog(), &relationships())
            .expect_err("unconfirmed relationship should be rejected");
        assert_eq!(error[0].kind, SqlValidationErrorKind::ClarificationRequired);
    }

    #[test]
    fn warns_on_many_to_many_join() {
        let sql = "SELECT c.id FROM employees e JOIN checkups c ON e.status = c.employee_id";
        let inspection =
            SqlQueryInspector::inspect(sql, &catalog(), &relationships()).expect("inspection");
        assert!(
            inspection
                .warnings
                .iter()
                .any(|warning| warning.contains("many-to-many"))
        );
        assert_eq!(
            inspection.plan.joins[0].cardinality,
            Some(JoinCardinality::ManyToMany)
        );
    }

    #[test]
    fn detects_type_mismatch() {
        let sql = "SELECT id FROM employees WHERE status > 1";
        let error = SqlQueryInspector::inspect(sql, &catalog(), &relationships())
            .expect_err("type mismatch should be rejected");
        assert_eq!(error[0].kind, SqlValidationErrorKind::TypeMismatch);
    }
}
