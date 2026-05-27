use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::{
    AppRepository, CoreError, JoinCardinality, JoinType, Project, ProjectPaths, Relationship,
    RelationshipId, RelationshipService,
};
use sqlite::SqliteAppRepository;

use crate::helpers;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn parse_join_type(value: &str) -> Result<JoinType> {
    match value {
        "inner" => Ok(JoinType::Inner),
        "left" => Ok(JoinType::Left),
        other => Err(anyhow::anyhow!(CoreError::InvalidInput(format!(
            "unsupported join type: {other}"
        )))),
    }
}

fn parse_cardinality(value: &str) -> Result<JoinCardinality> {
    match value {
        "one-to-one" => Ok(JoinCardinality::OneToOne),
        "one-to-many" => Ok(JoinCardinality::OneToMany),
        "many-to-one" => Ok(JoinCardinality::ManyToOne),
        "many-to-many" => Ok(JoinCardinality::ManyToMany),
        other => Err(anyhow::anyhow!(CoreError::InvalidInput(format!(
            "unsupported cardinality: {other}"
        )))),
    }
}

pub(crate) fn format_relationship_suggestions(
    suggestions: &[app_core::RelationshipSuggestion],
) -> String {
    let mut output = String::new();

    for suggestion in suggestions {
        use std::fmt::Write as _;

        let relationship = &suggestion.relationship;
        let _ = writeln!(
            output,
            "{}: {}.{} -> {}.{} {:?} {:?} confirmed={} reason={}",
            relationship.name,
            relationship.left_table,
            relationship.left_column,
            relationship.right_table,
            relationship.right_column,
            relationship.join_type,
            relationship.cardinality,
            relationship.confirmed_by_user,
            suggestion.reason
        );
    }

    if output.ends_with('\n') {
        output
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------------
// Relation list
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn relation_list(root: PathBuf) -> Result<()> {
    let project = helpers::load_project(&root)?;
    relation_list_for_loaded_project(project)
}

pub(crate) fn relation_list_for_project(root: PathBuf, project_key: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    relation_list_for_loaded_project(project)
}

fn relation_list_for_loaded_project(project: Project) -> Result<()> {
    let repository = SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
    let relationships = repository
        .list_relationships(project.id)
        .context("failed to load relationships")?;

    for relationship in relationships {
        println!(
            "{}: {}.{} -> {}.{} {:?} {:?} confirmed={}",
            relationship.name,
            relationship.left_table,
            relationship.left_column,
            relationship.right_table,
            relationship.right_column,
            relationship.join_type,
            relationship.cardinality,
            relationship.confirmed_by_user
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Relation suggest
// ---------------------------------------------------------------------------

pub(crate) fn relation_suggest_for_project(root: PathBuf, project_key: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    relation_suggest_for_loaded_project(project)
}

fn relation_suggest_for_loaded_project(project: Project) -> Result<()> {
    let repository = SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
    let service = RelationshipService::new(repository);
    let suggestions = service
        .suggest_relationships(project.id)
        .context("failed to suggest relationships")?;

    let output = format_relationship_suggestions(&suggestions);
    if !output.is_empty() {
        print!("{output}");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Relation confirm
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn relation_confirm(
    root: PathBuf,
    name: String,
    left_table: String,
    left_column: String,
    right_table: String,
    right_column: String,
    join_type: String,
    cardinality: String,
) -> Result<()> {
    let project = helpers::load_project(&root)?;
    relation_confirm_for_loaded_project(
        project,
        name,
        left_table,
        left_column,
        right_table,
        right_column,
        join_type,
        cardinality,
    )
}

pub(crate) fn relation_confirm_for_project(
    root: PathBuf,
    project_key: String,
    name: String,
    left_table: String,
    left_column: String,
    right_table: String,
    right_column: String,
    join_type: String,
    cardinality: String,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    relation_confirm_for_loaded_project(
        project,
        name,
        left_table,
        left_column,
        right_table,
        right_column,
        join_type,
        cardinality,
    )
}

fn relation_confirm_for_loaded_project(
    project: Project,
    name: String,
    left_table: String,
    left_column: String,
    right_table: String,
    right_column: String,
    join_type: String,
    cardinality: String,
) -> Result<()> {
    let mut repository =
        SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
    let relationship = Relationship {
        id: RelationshipId::new(),
        name,
        left_table,
        left_column,
        right_table,
        right_column,
        join_type: parse_join_type(&join_type)?,
        cardinality: parse_cardinality(&cardinality)?,
        confirmed_by_user: true,
    };

    repository
        .save_relationship(project.id, &relationship)
        .context("failed to save relationship")?;
    println!("confirmed relationship `{}`", relationship.name);
    Ok(())
}
