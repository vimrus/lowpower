use app_core::SqlPreview;

fn width(value: &str) -> usize {
    value.chars().count()
}

fn truncate(value: &str, max_width: usize) -> String {
    let single_line = value.replace('\n', " ");
    if width(&single_line) <= max_width {
        return single_line;
    }
    if max_width <= 3 {
        return ".".repeat(max_width);
    }

    let mut result = String::new();
    for ch in single_line.chars().take(max_width - 3) {
        result.push(ch);
    }
    result.push_str("...");
    result
}

fn pad(value: &str, width: usize) -> String {
    format!(
        "{value}{}",
        " ".repeat(width.saturating_sub(crate_width(value)))
    )
}

fn crate_width(value: &str) -> usize {
    width(value)
}

fn border(left: char, mid: char, right: char, widths: &[usize]) -> String {
    let mut line = String::new();
    line.push(left);
    for (index, width) in widths.iter().enumerate() {
        line.push_str(&"─".repeat(*width + 2));
        line.push(if index + 1 == widths.len() {
            right
        } else {
            mid
        });
    }
    line
}

fn row(values: &[String], widths: &[usize]) -> String {
    let mut line = String::new();
    line.push('│');
    for (value, width) in values.iter().zip(widths.iter()) {
        line.push(' ');
        line.push_str(&pad(value, *width));
        line.push(' ');
        line.push('│');
    }
    line
}

pub fn render_sql_preview(preview: &SqlPreview) -> String {
    let max_width = 60;
    let header_names = preview
        .columns
        .iter()
        .map(|column| truncate(&column.name, max_width))
        .collect::<Vec<_>>();
    let header_types = preview
        .columns
        .iter()
        .map(|column| truncate(&column.duckdb_type.to_ascii_lowercase(), max_width))
        .collect::<Vec<_>>();
    let rows = preview
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|value| {
                    if value.is_empty() {
                        "NULL".to_owned()
                    } else {
                        truncate(value, max_width)
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();

    let mut widths = vec![0; preview.columns.len()];
    for (index, value) in header_names.iter().enumerate() {
        widths[index] = widths[index].max(width(value));
    }
    for (index, value) in header_types.iter().enumerate() {
        widths[index] = widths[index].max(width(value));
    }
    for values in &rows {
        for (index, value) in values.iter().enumerate() {
            widths[index] = widths[index].max(width(value));
        }
    }

    let mut lines = Vec::new();
    lines.push(border('┌', '┬', '┐', &widths));
    lines.push(row(&header_names, &widths));
    lines.push(row(&header_types, &widths));
    lines.push(border('├', '┼', '┤', &widths));
    for values in &rows {
        lines.push(row(values, &widths));
    }
    lines.push(border('└', '┴', '┘', &widths));
    if preview.truncated {
        lines.push(format!(
            "showing {} rows ({} ms)",
            preview.displayed_rows, preview.elapsed_ms
        ));
    } else {
        lines.push(format!(
            "{} {} ({} ms)",
            preview.displayed_rows,
            if preview.displayed_rows == 1 {
                "row"
            } else {
                "rows"
            },
            preview.elapsed_ms
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{SqlPreview, SqlPreviewColumn};

    #[test]
    fn renders_duckbox_like_output() {
        let rendered = render_sql_preview(&SqlPreview {
            columns: vec![
                SqlPreviewColumn {
                    name: "user_id".to_owned(),
                    duckdb_type: "VARCHAR".to_owned(),
                },
                SqlPreviewColumn {
                    name: "amount".to_owned(),
                    duckdb_type: "INTEGER".to_owned(),
                },
            ],
            rows: vec![vec!["u1".to_owned(), "10".to_owned()]],
            displayed_rows: 1,
            total_rows: Some(1),
            truncated: false,
            elapsed_ms: 4,
        });

        assert!(rendered.contains("user_id"));
        assert!(rendered.contains("varchar"));
        assert!(rendered.contains("1 row (4 ms)"));
    }
}
