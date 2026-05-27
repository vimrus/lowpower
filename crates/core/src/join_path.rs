use crate::domain::{JoinCardinality, Relationship};
use crate::ports::{CoreError, CoreResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinStep {
    pub relationship: Relationship,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinPath {
    pub steps: Vec<JoinStep>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinPathResolver;

impl JoinPathResolver {
    pub fn resolve(
        relationships: &[Relationship],
        from_table: &str,
        to_table: &str,
    ) -> CoreResult<JoinPath> {
        let confirmed: Vec<_> = relationships
            .iter()
            .filter(|relationship| relationship.confirmed_by_user)
            .collect();

        let mut direct: Vec<&Relationship> = confirmed
            .into_iter()
            .filter(|relationship| {
                (relationship.left_table == from_table && relationship.right_table == to_table)
                    || (relationship.left_table == to_table
                        && relationship.right_table == from_table)
            })
            .collect();

        if direct.is_empty() {
            return Err(CoreError::UnconfirmedRelationship(format!(
                "no confirmed direct relationship between `{from_table}` and `{to_table}`"
            )));
        }

        if direct.len() > 1 {
            return Err(CoreError::AmbiguousJoinPath(format!(
                "multiple confirmed direct relationships between `{from_table}` and `{to_table}`"
            )));
        }

        let relationship = direct.remove(0).clone();
        let mut warnings = Vec::new();
        if relationship.cardinality == JoinCardinality::ManyToMany {
            warnings.push(format!(
                "many-to-many relationship `{}` between `{}` and `{}` may duplicate rows",
                relationship.name, relationship.left_table, relationship.right_table
            ));
        }

        Ok(JoinPath {
            steps: vec![JoinStep { relationship }],
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::{JoinCardinality, JoinType, Relationship, RelationshipId};

    use super::*;

    fn relationship(name: &str, confirmed: bool, cardinality: JoinCardinality) -> Relationship {
        Relationship {
            id: RelationshipId::new(),
            name: name.to_owned(),
            left_table: "orders".to_owned(),
            left_column: "user_id".to_owned(),
            right_table: "users".to_owned(),
            right_column: "id".to_owned(),
            join_type: JoinType::Inner,
            cardinality,
            confirmed_by_user: confirmed,
        }
    }

    #[test]
    fn unconfirmed_relationship_is_not_used_for_path() {
        let err = JoinPathResolver::resolve(
            &[relationship(
                "orders_users",
                false,
                JoinCardinality::ManyToOne,
            )],
            "orders",
            "users",
        )
        .expect_err("unconfirmed relationship should not resolve");

        assert!(matches!(err, CoreError::UnconfirmedRelationship(_)));
    }

    #[test]
    fn confirmed_relationship_can_be_used_for_path() {
        let path = JoinPathResolver::resolve(
            &[relationship(
                "orders_users",
                true,
                JoinCardinality::ManyToOne,
            )],
            "orders",
            "users",
        )
        .expect("confirmed relationship should resolve");

        assert_eq!(path.steps.len(), 1);
        assert!(path.warnings.is_empty());
        assert_eq!(path.steps[0].relationship.name, "orders_users");
    }

    #[test]
    fn many_to_many_produces_warning() {
        let path = JoinPathResolver::resolve(
            &[relationship(
                "orders_users",
                true,
                JoinCardinality::ManyToMany,
            )],
            "orders",
            "users",
        )
        .expect("many-to-many should resolve with warning");

        assert_eq!(path.steps.len(), 1);
        assert_eq!(path.warnings.len(), 1);
        assert!(path.warnings[0].contains("many-to-many"));
    }
}
