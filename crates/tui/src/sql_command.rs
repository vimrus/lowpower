#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashCommand {
    Sql { sql: String },
}

pub fn parse_slash_command(input: &str) -> Option<SlashCommand> {
    if input == "/sql" {
        return Some(SlashCommand::Sql { sql: String::new() });
    }

    input.strip_prefix("/sql ").map(|sql| SlashCommand::Sql {
        sql: sql.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sql_command() {
        assert_eq!(
            parse_slash_command("/sql SELECT 1"),
            Some(SlashCommand::Sql {
                sql: "SELECT 1".to_owned()
            })
        );
    }

    #[test]
    fn does_not_misclassify_other_input() {
        assert_eq!(parse_slash_command("分析留存"), None);
        assert_eq!(parse_slash_command("/sqlx SELECT 1"), None);
    }

    #[test]
    fn accepts_empty_sql_for_validation() {
        assert_eq!(
            parse_slash_command("/sql"),
            Some(SlashCommand::Sql { sql: String::new() })
        );
    }
}
