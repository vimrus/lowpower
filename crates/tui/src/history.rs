use app_core::SessionEvent;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryCellKind {
    User,
    Assistant,
    System,
    Tool,
    Event,
    Sql,
}

impl HistoryCellKind {
    fn label(self) -> &'static str {
        match self {
            HistoryCellKind::User => "user",
            HistoryCellKind::Assistant => "assistant",
            HistoryCellKind::System => "system",
            HistoryCellKind::Tool => "tool",
            HistoryCellKind::Event => "event",
            HistoryCellKind::Sql => "sql",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            HistoryCellKind::User => "• ",
            HistoryCellKind::Assistant => "• ",
            HistoryCellKind::System => "• ",
            HistoryCellKind::Tool => "↳ ",
            HistoryCellKind::Event => "- ",
            HistoryCellKind::Sql => "↳ ",
        }
    }

    fn style(self) -> Style {
        Style::default()
            .fg(match self {
                HistoryCellKind::User => Color::Cyan,
                HistoryCellKind::Assistant => Color::Yellow,
                HistoryCellKind::System => Color::Gray,
                HistoryCellKind::Tool => Color::Magenta,
                HistoryCellKind::Event => Color::DarkGray,
                HistoryCellKind::Sql => Color::Green,
            })
            .add_modifier(Modifier::BOLD)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryCellStatus {
    Streaming,
    Completed,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCell {
    pub turn_id: Option<Uuid>,
    pub kind: HistoryCellKind,
    pub status: HistoryCellStatus,
    pub content: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryState {
    pub cells: Vec<HistoryCell>,
    pub scroll: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ContentPayload {
    content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnalysisPayload {
    content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TurnPayload {
    turn_id: Uuid,
    content: Option<String>,
    reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StagePayload {
    turn_id: Uuid,
    step: String,
    status: String,
    message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SqlPayload {
    rendered: Option<String>,
    message: Option<String>,
}

impl HistoryState {
    pub fn from_session_events(events: &[SessionEvent]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply_session_event(event);
        }
        state
    }

    pub fn apply_session_event(&mut self, event: &SessionEvent) {
        match event.event_type.as_str() {
            "message.user" => {
                if let Ok(payload) = parse_payload::<ContentPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::User,
                        status: HistoryCellStatus::Completed,
                        content: payload.content,
                    });
                }
            }
            "message.system" => {
                if let Ok(payload) = parse_payload::<ContentPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::System,
                        status: HistoryCellStatus::Completed,
                        content: payload.content,
                    });
                }
            }
            "agent.correction" => {
                if let Ok(payload) = parse_payload::<ContentPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::System,
                        status: HistoryCellStatus::Completed,
                        content: format!("agent.correction {}", payload.content),
                    });
                }
            }
            "agent.compacted" => {
                if let Ok(payload) = parse_payload::<ContentPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::System,
                        status: HistoryCellStatus::Completed,
                        content: format!("agent.compacted {}", payload.content),
                    });
                }
            }
            "tool.started" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.upsert_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Tool,
                        HistoryCellStatus::Streaming,
                        payload.content.unwrap_or_default(),
                    );
                }
            }
            "tool.completed" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.upsert_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Tool,
                        HistoryCellStatus::Completed,
                        payload.content.unwrap_or_default(),
                    );
                }
            }
            "tool.failed" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.upsert_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Tool,
                        HistoryCellStatus::Interrupted,
                        payload
                            .content
                            .unwrap_or_else(|| payload.reason.unwrap_or_default()),
                    );
                }
            }
            "turn.stage" => {
                if let Ok(payload) = parse_payload::<StagePayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: Some(payload.turn_id),
                        kind: HistoryCellKind::Event,
                        status: HistoryCellStatus::Completed,
                        content: format!(
                            "stage {} {} {}",
                            payload.step, payload.status, payload.message
                        ),
                    });
                }
            }
            "message.assistant.started" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.upsert_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Assistant,
                        HistoryCellStatus::Streaming,
                        payload.content.unwrap_or_default(),
                    );
                }
            }
            "message.assistant.delta" | "message.assistant.body" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.append_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Assistant,
                        payload.content.unwrap_or_default(),
                    );
                }
            }
            "message.assistant.completed" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.upsert_turn_cell(
                        payload.turn_id,
                        HistoryCellKind::Assistant,
                        HistoryCellStatus::Completed,
                        payload.content.unwrap_or_default(),
                    );
                }
            }
            "turn.interrupted" => {
                if let Ok(payload) = parse_payload::<TurnPayload>(&event.payload_json) {
                    self.mark_turn_interrupted(payload.turn_id, payload.content);
                }
            }
            "sql.result" | "sql.error" => {
                if let Ok(payload) = parse_payload::<SqlPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::Sql,
                        status: if event.event_type == "sql.error" {
                            HistoryCellStatus::Interrupted
                        } else {
                            HistoryCellStatus::Completed
                        },
                        content: payload
                            .rendered
                            .or(payload.message)
                            .unwrap_or_else(|| event.payload_json.clone()),
                    });
                }
            }
            "analysis.report" => {
                if let Ok(payload) = parse_payload::<AnalysisPayload>(&event.payload_json) {
                    self.cells.push(HistoryCell {
                        turn_id: None,
                        kind: HistoryCellKind::System,
                        status: HistoryCellStatus::Completed,
                        content: payload.content,
                    });
                }
            }
            _ => {
                self.cells.push(HistoryCell {
                    turn_id: None,
                    kind: HistoryCellKind::Event,
                    status: HistoryCellStatus::Completed,
                    content: format!("{} {}", event.event_type, event.payload_json),
                });
            }
        }
    }

    pub fn to_text(&self) -> Text<'static> {
        let mut lines = Vec::new();
        for cell in &self.cells {
            let mut header = vec![Span::styled(cell.kind.prefix(), cell.kind.style())];
            header.push(Span::styled(
                cell.kind.label(),
                cell.kind.style().add_modifier(Modifier::BOLD),
            ));
            header.push(Span::raw(match cell.status {
                HistoryCellStatus::Streaming => " · streaming",
                HistoryCellStatus::Completed => "",
                HistoryCellStatus::Interrupted => " · interrupted",
            }));
            lines.push(Line::from(header));
            for line in cell.content.lines() {
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::raw(line.to_owned()),
                ]));
            }
            lines.push(Line::from(""));
        }
        Text::from(lines)
    }

    fn upsert_turn_cell(
        &mut self,
        turn_id: Uuid,
        kind: HistoryCellKind,
        status: HistoryCellStatus,
        content: String,
    ) {
        if let Some(index) = self.find_turn(turn_id, kind) {
            let cell = &mut self.cells[index];
            cell.status = status;
            if !content.is_empty() {
                cell.content = content;
            }
            cell.turn_id = Some(turn_id);
            return;
        }

        self.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind,
            status,
            content,
        });
    }

    fn append_turn_cell(&mut self, turn_id: Uuid, kind: HistoryCellKind, content: String) {
        if let Some(index) = self.find_turn(turn_id, kind) {
            let cell = &mut self.cells[index];
            if !cell.content.is_empty() && !content.is_empty() {
                cell.content.push('\n');
            }
            cell.content.push_str(&content);
            return;
        }

        self.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind,
            status: HistoryCellStatus::Streaming,
            content,
        });
    }

    fn mark_turn_interrupted(&mut self, turn_id: Uuid, content: Option<String>) {
        if let Some(index) = self.find_turn(turn_id, HistoryCellKind::Assistant) {
            let cell = &mut self.cells[index];
            cell.status = HistoryCellStatus::Interrupted;
            if let Some(content) = content {
                if !content.is_empty() {
                    if !cell.content.is_empty() {
                        cell.content.push('\n');
                    }
                    cell.content.push_str(&content);
                }
            }
            return;
        }

        self.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind: HistoryCellKind::Assistant,
            status: HistoryCellStatus::Interrupted,
            content: content.unwrap_or_else(|| "turn interrupted".to_owned()),
        });
    }

    fn find_turn(&self, turn_id: Uuid, kind: HistoryCellKind) -> Option<usize> {
        self.cells
            .iter()
            .position(|cell| cell.turn_id == Some(turn_id) && cell.kind == kind)
    }
}

fn parse_payload<T: DeserializeOwned>(payload_json: &str) -> Result<T, serde_json::Error> {
    serde_json::from_str(payload_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event_type: &str, payload_json: &str, idx: i64) -> SessionEvent {
        SessionEvent {
            id: Uuid::nil(),
            session_id: Uuid::nil(),
            event_index: idx,
            event_type: event_type.to_owned(),
            payload_json: payload_json.to_owned(),
            created_at: None,
        }
    }

    #[test]
    fn replay_merges_streaming_assistant_deltas() {
        let turn_id = Uuid::new_v4();
        let events = vec![
            event("message.user", r#"{"content":"为什么下降？"}"#, 0),
            event(
                "message.assistant.started",
                &format!(r#"{{"turn_id":"{turn_id}","content":"正在分析"}}"#),
                1,
            ),
            event(
                "message.assistant.delta",
                &format!(r#"{{"turn_id":"{turn_id}","content":"第一段"}}"#),
                2,
            ),
            event(
                "message.assistant.delta",
                &format!(r#"{{"turn_id":"{turn_id}","content":"第二段"}}"#),
                3,
            ),
            event(
                "message.assistant.completed",
                &format!(r#"{{"turn_id":"{turn_id}","content":"最终答案"}}"#),
                4,
            ),
        ];

        let state = HistoryState::from_session_events(&events);
        assert_eq!(state.cells.len(), 2);
        assert_eq!(state.cells[0].kind, HistoryCellKind::User);
        assert_eq!(state.cells[1].kind, HistoryCellKind::Assistant);
        assert_eq!(state.cells[1].content, "最终答案");
        assert_eq!(state.cells[1].status, HistoryCellStatus::Completed);
    }

    #[test]
    fn replay_keeps_stage_events_in_order() {
        let turn_id = Uuid::new_v4();
        let events = vec![
            event(
                "turn.stage",
                &format!(
                    r#"{{"turn_id":"{turn_id}","step":"Respond","status":"Respond","message":"planning"}}"#
                ),
                0,
            ),
            event(
                "message.assistant.body",
                &format!(r#"{{"turn_id":"{turn_id}","content":"safe body"}}"#),
                1,
            ),
            event(
                "message.assistant.completed",
                &format!(r#"{{"turn_id":"{turn_id}","content":"final"}}"#),
                2,
            ),
        ];

        let state = HistoryState::from_session_events(&events);
        assert_eq!(state.cells.len(), 2);
        assert_eq!(state.cells[0].kind, HistoryCellKind::Event);
        assert!(
            state.cells[0]
                .content
                .contains("stage Respond Respond planning")
        );
        assert_eq!(state.cells[1].kind, HistoryCellKind::Assistant);
        assert_eq!(state.cells[1].content, "final");
    }

    #[test]
    fn interrupted_turn_is_replayed() {
        let turn_id = Uuid::new_v4();
        let events = vec![
            event(
                "message.assistant.started",
                &format!(r#"{{"turn_id":"{turn_id}","content":"thinking"}}"#),
                0,
            ),
            event(
                "turn.interrupted",
                &format!(r#"{{"turn_id":"{turn_id}","content":"user interrupt"}}"#),
                1,
            ),
        ];

        let state = HistoryState::from_session_events(&events);
        assert_eq!(state.cells.len(), 1);
        assert_eq!(state.cells[0].status, HistoryCellStatus::Interrupted);
    }

    #[test]
    fn correction_and_compaction_events_are_replayed() {
        let events = vec![
            event("agent.correction", r#"{"content":"needs repair"}"#, 0),
            event("agent.compacted", r#"{"content":"trimmed context"}"#, 1),
        ];

        let state = HistoryState::from_session_events(&events);
        assert_eq!(state.cells.len(), 2);
        assert_eq!(state.cells[0].kind, HistoryCellKind::System);
        assert!(state.cells[0].content.starts_with("agent.correction "));
        assert_eq!(state.cells[1].kind, HistoryCellKind::System);
        assert!(state.cells[1].content.starts_with("agent.compacted "));
    }

    #[test]
    fn sql_events_are_replayed_as_sql_cells() {
        let events = vec![
            event(
                "sql.result",
                r#"{"rendered":"┌─┐\n│1│\n└─┘\n1 row (1 ms)"}"#,
                0,
            ),
            event(
                "sql.error",
                r#"{"message":"Catalog Error: missing table"}"#,
                1,
            ),
        ];

        let state = HistoryState::from_session_events(&events);
        assert_eq!(state.cells.len(), 2);
        assert_eq!(state.cells[0].kind, HistoryCellKind::Sql);
        assert_eq!(state.cells[0].status, HistoryCellStatus::Completed);
        assert_eq!(state.cells[1].kind, HistoryCellKind::Sql);
        assert_eq!(state.cells[1].status, HistoryCellStatus::Interrupted);
    }
}
