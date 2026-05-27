use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

const PLACEHOLDER: &str = "Type a message";

#[derive(Debug, Clone, Default)]
pub struct Composer {
    lines: Vec<String>,
    cursor_row: usize,
    cursor_col: usize,
}

impl Composer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.lines.push(String::new());
        self.cursor_row = 0;
        self.cursor_col = 0;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> ComposerAction {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return ComposerAction::Edited;
        }

        if key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::SHIFT) {
            self.insert_newline();
            return ComposerAction::Edited;
        }

        match key.code {
            KeyCode::Enter => ComposerAction::Submit(self.text()),
            KeyCode::Backspace => {
                self.backspace();
                ComposerAction::Edited
            }
            KeyCode::Left => {
                self.move_left();
                ComposerAction::Edited
            }
            KeyCode::Right => {
                self.move_right();
                ComposerAction::Edited
            }
            KeyCode::Up => {
                self.move_up();
                ComposerAction::Edited
            }
            KeyCode::Down => {
                self.move_down();
                ComposerAction::Edited
            }
            KeyCode::Char(ch) => {
                self.insert_char(ch);
                ComposerAction::Edited
            }
            _ => ComposerAction::Edited,
        }
    }

    pub fn render_text(&self) -> Text<'static> {
        if self.is_empty() {
            return Text::from(vec![Line::from(Span::styled(
                PLACEHOLDER.to_owned(),
                Style::default().fg(Color::Rgb(100, 100, 100)),
            ))]);
        }

        let mut lines: Vec<Line<'static>> = self
            .lines
            .iter()
            .map(|line| Line::from(Span::raw(line.clone())))
            .collect();
        if lines.is_empty() {
            lines.push(Line::from(""));
        }
        Text::from(lines)
    }

    pub fn widget(&self) -> Paragraph<'static> {
        let base_style = if self.is_empty() {
            Style::default().fg(Color::Gray)
        } else {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        };

        Paragraph::new(self.render_text()).style(base_style).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Cyan)),
        )
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() || (self.lines.len() == 1 && self.lines[0].is_empty())
    }

    fn insert_char(&mut self, ch: char) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        if let Some(line) = self.lines.get_mut(self.cursor_row) {
            let byte_col = char_to_byte_index(line, self.cursor_col);
            if byte_col >= line.len() {
                line.push(ch);
            } else {
                line.insert(byte_col, ch);
            }
            self.cursor_col += ch.len_utf8();
            self.cursor_col = char_count_prefix(line, char_to_byte_index(line, self.cursor_col));
        }
    }

    fn insert_newline(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        let current = self.lines[self.cursor_row].clone();
        let byte_col = char_to_byte_index(&current, self.cursor_col);
        let (left, right) = current.split_at(byte_col);
        self.lines[self.cursor_row] = left.to_owned();
        self.lines.insert(self.cursor_row + 1, right.to_owned());
        self.cursor_row += 1;
        self.cursor_col = 0;
    }

    fn backspace(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        if self.cursor_col > 0 {
            let line = &mut self.lines[self.cursor_row];
            let end = char_to_byte_index(line, self.cursor_col);
            let start = char_to_byte_index(line, self.cursor_col - 1);
            if start < end && end <= line.len() {
                line.replace_range(start..end, "");
                self.cursor_col -= 1;
            }
            return;
        }
        if self.cursor_row > 0 {
            let current = self.lines.remove(self.cursor_row);
            self.cursor_row -= 1;
            self.cursor_col = char_count(&self.lines[self.cursor_row]);
            self.lines[self.cursor_row].push_str(&current);
        }
    }

    fn move_left(&mut self) {
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self.lines[self.cursor_row].len();
        }
    }

    fn move_right(&mut self) {
        if self.cursor_row >= self.lines.len() {
            return;
        }
        let len = char_count(&self.lines[self.cursor_row]);
        if self.cursor_col < len {
            self.cursor_col += 1;
        } else if self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = 0;
        }
    }

    fn move_up(&mut self) {
        if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self
                .cursor_col
                .min(char_count(&self.lines[self.cursor_row]));
        }
    }

    fn move_down(&mut self) {
        if self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = self
                .cursor_col
                .min(char_count(&self.lines[self.cursor_row]));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerAction {
    Edited,
    Submit(String),
}

fn char_count(line: &str) -> usize {
    line.chars().count()
}

fn char_to_byte_index(line: &str, char_index: usize) -> usize {
    if char_index == 0 {
        return 0;
    }
    line.char_indices()
        .nth(char_index)
        .map(|(index, _)| index)
        .unwrap_or(line.len())
}

fn char_count_prefix(line: &str, byte_index: usize) -> usize {
    line[..byte_index.min(line.len())].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn enter_submits_message() {
        let mut composer = Composer::new();
        for ch in "hello".chars() {
            composer.handle_key(key(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        match composer.handle_key(key(KeyCode::Enter, KeyModifiers::NONE)) {
            ComposerAction::Submit(text) => assert_eq!(text, "hello"),
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn shift_enter_inserts_newline() {
        let mut composer = Composer::new();
        composer.handle_key(key(KeyCode::Char('h'), KeyModifiers::NONE));
        composer.handle_key(key(KeyCode::Enter, KeyModifiers::SHIFT));
        composer.handle_key(key(KeyCode::Char('i'), KeyModifiers::NONE));
        assert_eq!(composer.text(), "h\ni");
    }
}
