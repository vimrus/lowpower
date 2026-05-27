use ratatui::layout::{Constraint, Direction, Layout, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutSnapshot {
    pub root: Rect,
    pub header: Rect,
    pub history: Rect,
    pub input: Rect,
    pub footer: Rect,
}

pub fn compute_layout(area: Rect, input_height: u16, footer_height: u16) -> LayoutSnapshot {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),
            Constraint::Min(1),
            Constraint::Length(input_height),
            Constraint::Length(footer_height),
        ])
        .split(area);

    LayoutSnapshot {
        root: area,
        header: chunks[0],
        history: chunks[1],
        input: chunks[2],
        footer: chunks[3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_stays_pinned_to_bottom() {
        let layout = compute_layout(
            Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 24,
            },
            5,
            1,
        );
        assert_eq!(layout.header.height, 6);
        assert_eq!(layout.input.bottom(), 23);
        assert_eq!(layout.footer.bottom(), 24);
        assert!(layout.history.height > 0);
    }
}
