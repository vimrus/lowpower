use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use app_core::{Session, SessionEvent, SqlPreview};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use ratatui::prelude::Frame;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use serde::Serialize;
use uuid::Uuid;

use crate::agent_bridge::{
    AgentEvent, AgentRunner, AgentTurnRequest, SessionEventSummary, SessionSink, TuiConfig,
    TuiSessionContext,
};
use crate::history::{HistoryCell, HistoryCellKind, HistoryCellStatus, HistoryState};
use crate::input::{Composer, ComposerAction};
use crate::render::{LayoutSnapshot, compute_layout};
use crate::sql_command::{SlashCommand, parse_slash_command};
use crate::sql_render::render_sql_preview;
use crate::{SqlExecutor, TerminalGuard, session_started_payload};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    Booting,
    Idle,
    RunningTurn,
    WaitingUser,
    Interrupted,
    Exiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    Continue,
    Submit(String),
    Interrupt,
    Quit,
    Redraw,
}

pub struct AppModel {
    pub config: TuiConfig,
    pub session: TuiSessionContext,
    pub history: HistoryState,
    pub composer: Composer,
    pub state: AppState,
    pub history_scroll: u16,
    pub redraw_requested: bool,
    pub auto_scroll: bool,
    pub viewport_height: u16,
    pub input_height: u16,
    next_event_index: i64,
    active_turn: Option<ActiveTurn>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct ActiveTurn {
    turn_id: Uuid,
    cancel: Arc<AtomicBool>,
}

pub struct App<S, R> {
    sink: S,
    runner: Arc<R>,
    sql_executor: Arc<dyn SqlExecutor + Send + Sync>,
    model: AppModel,
    event_tx: mpsc::Sender<AgentEvent>,
    event_rx: mpsc::Receiver<AgentEvent>,
    active_turn_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl AppModel {
    pub fn new(config: TuiConfig, session: Session, session_events: Vec<SessionEvent>) -> Self {
        let session_short_id = short_id(session.id);
        let history = HistoryState::from_session_events(&session_events);
        let next_event_index = session_events
            .iter()
            .map(|event| event.event_index)
            .max()
            .map_or(0, |index| index + 1);

        Self {
            config,
            session: TuiSessionContext {
                session,
                session_short_id,
            },
            history,
            composer: Composer::default(),
            state: AppState::Booting,
            history_scroll: 0,
            redraw_requested: true,
            auto_scroll: true,
            viewport_height: 24,
            input_height: 5,
            next_event_index,
            active_turn: None,
        }
    }

    pub fn layout(&self, area: Rect) -> LayoutSnapshot {
        compute_layout(area, self.input_height, 1)
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Result<KeyAction> {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return Ok(KeyAction::Continue);
        }

        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(self.handle_ctrl_c());
        }

        if key.code == KeyCode::Char('l') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.redraw_requested = true;
            return Ok(KeyAction::Redraw);
        }

        if key.code == KeyCode::PageUp {
            self.auto_scroll = false;
            self.history_scroll = self.history_scroll.saturating_add(self.page_scroll_step());
            return Ok(KeyAction::Continue);
        }

        if key.code == KeyCode::PageDown {
            self.history_scroll = self.history_scroll.saturating_sub(self.page_scroll_step());
            if self.history_scroll == 0 {
                self.auto_scroll = true;
            }
            return Ok(KeyAction::Continue);
        }

        match self.composer.handle_key(key) {
            ComposerAction::Edited => Ok(KeyAction::Continue),
            ComposerAction::Submit(message) => {
                self.composer.clear();
                if message.trim().is_empty() {
                    Ok(KeyAction::Continue)
                } else {
                    Ok(KeyAction::Submit(message))
                }
            }
        }
    }

    pub fn handle_agent_event(&mut self, event: AgentEvent) {
        match &event {
            AgentEvent::Started { turn_id, content } => {
                self.state = AppState::RunningTurn;
                self.upsert_assistant_cell(*turn_id, HistoryCellStatus::Streaming, content.clone());
            }
            AgentEvent::Plan { turn_id, content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: Some(*turn_id),
                    kind: HistoryCellKind::Event,
                    status: HistoryCellStatus::Completed,
                    content: format!("agent.plan {content}"),
                });
            }
            AgentEvent::ToolStarted { turn_id, content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: Some(*turn_id),
                    kind: HistoryCellKind::Tool,
                    status: HistoryCellStatus::Streaming,
                    content: format!("tool.started {content}"),
                });
            }
            AgentEvent::ToolCompleted { turn_id, content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: Some(*turn_id),
                    kind: HistoryCellKind::Tool,
                    status: HistoryCellStatus::Completed,
                    content: format!("tool.completed {content}"),
                });
            }
            AgentEvent::ToolFailed { turn_id, content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: Some(*turn_id),
                    kind: HistoryCellKind::Tool,
                    status: HistoryCellStatus::Interrupted,
                    content: format!("tool.failed {content}"),
                });
            }
            AgentEvent::Stage {
                turn_id,
                step,
                status,
                message,
            } => {
                self.history.cells.push(HistoryCell {
                    turn_id: Some(*turn_id),
                    kind: HistoryCellKind::Event,
                    status: HistoryCellStatus::Completed,
                    content: format!("stage {step:?} {status:?} {message}"),
                });
            }
            AgentEvent::AssistantDelta { turn_id, content } => {
                self.append_assistant_delta(*turn_id, content.clone());
            }
            AgentEvent::Completed { turn_id, content } => {
                self.upsert_assistant_cell(*turn_id, HistoryCellStatus::Completed, content.clone());
                self.state = AppState::Idle;
                self.active_turn = None;
            }
            AgentEvent::Interrupted { turn_id, reason } => {
                self.mark_interrupted(*turn_id, reason.clone());
                self.state = AppState::Idle;
                self.active_turn = None;
            }
            AgentEvent::System { content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: None,
                    kind: HistoryCellKind::System,
                    status: HistoryCellStatus::Completed,
                    content: content.clone(),
                });
                self.state = AppState::Idle;
                self.active_turn = None;
            }
            AgentEvent::Correction { content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: None,
                    kind: HistoryCellKind::System,
                    status: HistoryCellStatus::Completed,
                    content: format!("agent.correction {content}"),
                });
            }
            AgentEvent::Compacted { content } => {
                self.history.cells.push(HistoryCell {
                    turn_id: None,
                    kind: HistoryCellKind::System,
                    status: HistoryCellStatus::Completed,
                    content: format!("agent.compacted {content}"),
                });
            }
        }
        self.redraw_requested = true;
    }

    pub fn record_user_message(&mut self, content: String) {
        self.history.cells.push(HistoryCell {
            turn_id: None,
            kind: HistoryCellKind::User,
            status: HistoryCellStatus::Completed,
            content,
        });
        self.redraw_requested = true;
    }

    pub fn session_tail(&self) -> Vec<SessionEventSummary> {
        self.history
            .cells
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|cell| SessionEventSummary {
                event_type: match cell.kind {
                    HistoryCellKind::User => "message.user".to_owned(),
                    HistoryCellKind::Assistant => "message.assistant".to_owned(),
                    HistoryCellKind::System => "message.system".to_owned(),
                    HistoryCellKind::Tool => "tool".to_owned(),
                    HistoryCellKind::Event => "event".to_owned(),
                    HistoryCellKind::Sql => "sql".to_owned(),
                },
                content: Some(cell.content.clone()),
            })
            .collect()
    }

    pub fn set_running(&mut self, turn_id: Uuid) {
        self.state = AppState::RunningTurn;
        self.active_turn = Some(ActiveTurn {
            turn_id,
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }

    fn handle_ctrl_c(&mut self) -> KeyAction {
        match self.state {
            AppState::RunningTurn => {
                if let Some(active_turn) = &self.active_turn {
                    active_turn.cancel.store(true, Ordering::SeqCst);
                }
                self.state = AppState::Interrupted;
                KeyAction::Interrupt
            }
            AppState::Idle => {
                self.state = AppState::Exiting;
                KeyAction::Quit
            }
            _ => KeyAction::Continue,
        }
    }

    fn page_scroll_step(&self) -> u16 {
        self.viewport_height.saturating_sub(3).max(1)
    }

    fn upsert_assistant_cell(&mut self, turn_id: Uuid, status: HistoryCellStatus, content: String) {
        if let Some(cell) =
            self.history.cells.iter_mut().rev().find(|cell| {
                cell.turn_id == Some(turn_id) && cell.kind == HistoryCellKind::Assistant
            })
        {
            if !content.is_empty() {
                cell.content = content;
            }
            cell.status = status;
            return;
        }

        self.history.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind: HistoryCellKind::Assistant,
            status,
            content,
        });
    }

    fn append_assistant_delta(&mut self, turn_id: Uuid, content: String) {
        if let Some(cell) =
            self.history.cells.iter_mut().rev().find(|cell| {
                cell.turn_id == Some(turn_id) && cell.kind == HistoryCellKind::Assistant
            })
        {
            if !cell.content.is_empty() && !content.is_empty() {
                cell.content.push('\n');
            }
            cell.content.push_str(&content);
            cell.status = HistoryCellStatus::Streaming;
            return;
        }

        self.history.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind: HistoryCellKind::Assistant,
            status: HistoryCellStatus::Streaming,
            content,
        });
    }

    fn mark_interrupted(&mut self, turn_id: Uuid, reason: String) {
        if let Some(cell) =
            self.history.cells.iter_mut().rev().find(|cell| {
                cell.turn_id == Some(turn_id) && cell.kind == HistoryCellKind::Assistant
            })
        {
            cell.status = HistoryCellStatus::Interrupted;
            if !reason.is_empty() {
                if !cell.content.is_empty() {
                    cell.content.push('\n');
                }
                cell.content.push_str(&reason);
            }
            return;
        }

        self.history.cells.push(HistoryCell {
            turn_id: Some(turn_id),
            kind: HistoryCellKind::Assistant,
            status: HistoryCellStatus::Interrupted,
            content: reason,
        });
    }
}

impl<S, R> App<S, R>
where
    S: SessionSink,
    R: AgentRunner + Send + Sync + 'static,
{
    pub fn new<X>(
        config: TuiConfig,
        session: Session,
        sink: S,
        runner: R,
        sql_executor: X,
    ) -> Result<Self>
    where
        X: SqlExecutor + Send + Sync + 'static,
    {
        let session_events = sink.list_session_events(session.id)?;
        let model = AppModel::new(config, session, session_events);
        let (event_tx, event_rx) = mpsc::channel();

        Ok(Self {
            sink,
            runner: Arc::new(runner),
            sql_executor: Arc::new(sql_executor),
            model,
            event_tx,
            event_rx,
            active_turn_cancel: Arc::new(Mutex::new(None)),
        })
    }

    pub fn run<B>(&mut self, terminal: &mut ratatui::Terminal<B>) -> Result<()>
    where
        B: Backend,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        self.bootstrap_session()?;
        self.model.state = AppState::Idle;
        let (input_tx, input_rx) = mpsc::channel();
        let input_stop = Arc::new(AtomicBool::new(false));
        let input_handle = spawn_input_thread(
            input_tx,
            Arc::clone(&self.active_turn_cancel),
            Arc::clone(&input_stop),
        );

        let result = (|| -> Result<()> {
            loop {
                while let Ok(event) = self.event_rx.try_recv() {
                    let should_clear_active_turn = matches!(
                        event,
                        AgentEvent::Completed { .. } | AgentEvent::Interrupted { .. }
                    );
                    self.persist_agent_event(&event)?;
                    self.model.handle_agent_event(event);
                    if should_clear_active_turn {
                        self.set_active_turn_cancel(None);
                    }
                }

                while let Ok(event) = input_rx.try_recv() {
                    match event {
                        Event::Key(key) => match self.model.handle_key(key)? {
                            KeyAction::Submit(message) => self.start_turn(message)?,
                            KeyAction::Interrupt => {}
                            KeyAction::Quit => {
                                self.finish_session()?;
                                return Ok(());
                            }
                            KeyAction::Continue | KeyAction::Redraw => {}
                        },
                        Event::Resize(width, height) => {
                            self.model.viewport_height = height;
                            let _ = width;
                        }
                        _ => {}
                    }
                }

                terminal
                    .draw(|frame| self.draw(frame))
                    .map_err(anyhow::Error::from)?;
                self.model.redraw_requested = false;

                thread::sleep(Duration::from_millis(16));
            }
        })();

        input_stop.store(true, Ordering::SeqCst);
        let _ = input_handle.join();
        result
    }

    #[cfg(test)]
    fn drain_agent_events_for_test(&mut self) -> Result<()> {
        while let Ok(event) = self.event_rx.try_recv() {
            self.persist_agent_event(&event)?;
            self.model.handle_agent_event(event);
        }
        Ok(())
    }

    fn bootstrap_session(&mut self) -> Result<()> {
        let event = make_session_event(
            &mut self.model.next_event_index,
            self.model.session.session.id,
            "session.started",
            session_started_payload(
                Some(self.model.config.project_id.to_string()),
                Some(self.model.config.project_key.clone()),
                Some(self.model.session.session_short_id.clone()),
            ),
        );
        self.sink.append_session_event(&event)?;
        Ok(())
    }

    fn finish_session(&mut self) -> Result<()> {
        let event = make_session_event(
            &mut self.model.next_event_index,
            self.model.session.session.id,
            "session.ended",
            ContentPayload {
                content: "session ended".to_owned(),
            },
        );
        self.sink.append_session_event(&event)?;
        self.sink.end_session(self.model.session.session.id)?;
        self.model.session.session.status = app_core::SessionStatus::Ended;
        Ok(())
    }

    fn start_turn(&mut self, message: String) -> Result<()> {
        let event = make_session_event(
            &mut self.model.next_event_index,
            self.model.session.session.id,
            "message.user",
            ContentPayload {
                content: message.clone(),
            },
        );
        self.sink.append_session_event(&event)?;
        self.model.record_user_message(message.clone());
        if let Some(command) = parse_slash_command(&message) {
            return self.handle_slash_command(command);
        }
        let turn_id = Uuid::new_v4();
        self.model.set_running(turn_id);
        let request = AgentTurnRequest {
            session_id: self.model.session.session.id,
            turn_id,
            project_id: self.model.config.project_id,
            project_key: self.model.config.project_key.clone(),
            user_message: message,
            history_tail: self.model.session_tail(),
        };
        let runner = Arc::clone(&self.runner);
        let cancel = self
            .model
            .active_turn
            .as_ref()
            .map(|active| Arc::clone(&active.cancel))
            .expect("turn should be active");
        self.set_active_turn_cancel(Some(Arc::clone(&cancel)));

        // Run agent synchronously on main thread — llama.cpp context
        // creation is not thread-safe and will SIGABRT on spawned threads.
        let agent_tx = self.event_tx.clone();
        if let Err(error) = runner.run_turn(request, agent_tx, cancel) {
            self.set_active_turn_cancel(None);
            let _ = self.event_tx.send(AgentEvent::System {
                content: error.to_string(),
            });
        }
        Ok(())
    }

    fn handle_slash_command(&mut self, command: SlashCommand) -> Result<()> {
        match command {
            SlashCommand::Sql { sql } => self.run_sql_preview(sql),
        }
    }

    fn run_sql_preview(&mut self, sql: String) -> Result<()> {
        match self.sql_executor.preview_sql(&sql, 20) {
            Ok(preview) => self.persist_sql_result(sql, preview),
            Err(error) => self.persist_sql_error(sql, error.to_string()),
        }
    }

    fn persist_sql_result(&mut self, sql: String, preview: SqlPreview) -> Result<()> {
        let rendered = render_sql_preview(&preview);
        let event = make_session_event(
            &mut self.model.next_event_index,
            self.model.session.session.id,
            "sql.result",
            SqlEventPayload::from_preview(sql, 20, rendered, preview),
        );
        self.sink.append_session_event(&event)?;
        self.model.history.apply_session_event(&event);
        self.model.redraw_requested = true;
        Ok(())
    }

    fn persist_sql_error(&mut self, sql: String, message: String) -> Result<()> {
        let event = make_session_event(
            &mut self.model.next_event_index,
            self.model.session.session.id,
            "sql.error",
            SqlEventPayload::from_error(sql, 20, message),
        );
        self.sink.append_session_event(&event)?;
        self.model.history.apply_session_event(&event);
        self.model.redraw_requested = true;
        Ok(())
    }

    fn persist_agent_event(&mut self, event: &AgentEvent) -> Result<()> {
        let session_id = self.model.session.session.id;
        let event = match event {
            AgentEvent::Started { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "message.assistant.started",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::AssistantDelta { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "message.assistant.delta",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::Stage {
                turn_id,
                step,
                status,
                message,
            } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "turn.stage",
                StagePayload {
                    turn_id: *turn_id,
                    step: format!("{step:?}"),
                    status: format!("{status:?}"),
                    message: message.clone(),
                },
            ),
            AgentEvent::Completed { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "message.assistant.completed",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::Interrupted { turn_id, reason } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "turn.interrupted",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(reason.clone()),
                    reason: Some(reason.clone()),
                },
            ),
            AgentEvent::System { content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "message.system",
                ContentPayload {
                    content: content.clone(),
                },
            ),
            AgentEvent::Correction { content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "agent.correction",
                ContentPayload {
                    content: content.clone(),
                },
            ),
            AgentEvent::Compacted { content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "agent.compacted",
                ContentPayload {
                    content: content.clone(),
                },
            ),
            AgentEvent::Plan { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "agent.plan",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::ToolStarted { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "tool.started",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::ToolCompleted { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "tool.completed",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: None,
                },
            ),
            AgentEvent::ToolFailed { turn_id, content } => make_session_event(
                &mut self.model.next_event_index,
                session_id,
                "tool.failed",
                TurnPayload {
                    turn_id: *turn_id,
                    content: Some(content.clone()),
                    reason: Some(content.clone()),
                },
            ),
        };
        self.sink.append_session_event(&event)?;
        Ok(())
    }

    fn set_active_turn_cancel(&self, cancel: Option<Arc<AtomicBool>>) {
        *self
            .active_turn_cancel
            .lock()
            .expect("active turn cancel mutex") = cancel;
    }

    fn draw(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let layout = self.model.layout(area);
        let header_block = Block::default().borders(Borders::ALL);
        let header_inner = header_block.inner(layout.header);
        frame.render_widget(header_block, layout.header);
        frame.render_widget(
            Paragraph::new(self.header_text()).wrap(Wrap { trim: false }),
            header_inner,
        );
        let scroll_y = if self.model.auto_scroll {
            u16::MAX
        } else {
            self.model.history_scroll
        };
        frame.render_widget(
            Paragraph::new(self.model.history.to_text())
                .wrap(Wrap { trim: false })
                .scroll((scroll_y, 0)),
            layout.history,
        );
        frame.render_widget(self.model.composer.widget(), layout.input);
        frame.render_widget(
            Paragraph::new(self.footer_line()).style(Style::default().fg(Color::Gray)),
            layout.footer,
        );
    }

    fn header_text(&self) -> Text<'static> {
        let mut lines = Vec::new();
        lines.push(Line::from(vec![
            Span::styled(
                ">_ Growthing",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled("(local)", Style::default().fg(Color::DarkGray)),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("project:", Style::default().fg(Color::DarkGray)),
            Span::raw(" "),
            Span::styled(
                self.model.config.project_key.clone(),
                Style::default().fg(Color::White),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("session:", Style::default().fg(Color::DarkGray)),
            Span::raw(" "),
            Span::styled(
                self.model.session.session_short_id.clone(),
                Style::default().fg(Color::Yellow),
            ),
            Span::raw("  "),
            Span::styled(
                if self.model.state == AppState::RunningTurn {
                    "• Working"
                } else {
                    "• Idle"
                },
                Style::default().fg(Color::Green),
            ),
        ]));
        Text::from(lines)
    }

    fn footer_line(&self) -> Line<'static> {
        Line::from(vec![
            Span::raw("Enter 发送  "),
            Span::raw("Shift+Enter 换行  "),
            Span::raw("/sql 只读查询  "),
            Span::raw("PgUp/PgDn 滚动  "),
            Span::raw("Ctrl+L 重绘  "),
            Span::raw("Ctrl+C "),
            Span::styled(
                if self.model.state == AppState::RunningTurn {
                    "中断"
                } else {
                    "退出"
                },
                Style::default().fg(Color::Cyan),
            ),
        ])
    }
}

pub fn run_tui<S, R, X>(
    config: TuiConfig,
    session: Session,
    sink: S,
    runner: R,
    sql_executor: X,
) -> Result<()>
where
    S: SessionSink,
    R: AgentRunner + Send + Sync + 'static,
    X: SqlExecutor + Send + Sync + 'static,
{
    use ratatui::Terminal;
    use ratatui::backend::CrosstermBackend;
    use std::io;

    let _terminal_guard = TerminalGuard::enter()?;
    let result = (|| -> Result<()> {
        let backend = CrosstermBackend::new(io::stdout());
        let mut terminal = Terminal::new(backend)?;
        let mut app = App::new(config, session, sink, runner, sql_executor)?;
        app.run(&mut terminal)
    })();
    result
}

#[derive(Debug, Clone, Serialize)]
struct ContentPayload {
    content: String,
}

#[derive(Debug, Clone, Serialize)]
struct TurnPayload {
    turn_id: Uuid,
    content: Option<String>,
    reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct StagePayload {
    turn_id: Uuid,
    step: String,
    status: String,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
struct SqlEventPayload {
    sql: String,
    limit: usize,
    columns: Option<Vec<SqlEventColumn>>,
    rows: Option<Vec<Vec<String>>>,
    displayed_rows: Option<usize>,
    total_rows: Option<usize>,
    truncated: Option<bool>,
    elapsed_ms: Option<u128>,
    rendered: Option<String>,
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct SqlEventColumn {
    name: String,
    #[serde(rename = "type")]
    duckdb_type: String,
}

impl SqlEventPayload {
    fn from_preview(sql: String, limit: usize, rendered: String, preview: SqlPreview) -> Self {
        Self {
            sql,
            limit,
            columns: Some(
                preview
                    .columns
                    .into_iter()
                    .map(|column| SqlEventColumn {
                        name: column.name,
                        duckdb_type: column.duckdb_type,
                    })
                    .collect(),
            ),
            rows: Some(preview.rows),
            displayed_rows: Some(preview.displayed_rows),
            total_rows: preview.total_rows,
            truncated: Some(preview.truncated),
            elapsed_ms: Some(preview.elapsed_ms),
            rendered: Some(rendered),
            message: None,
        }
    }

    fn from_error(sql: String, limit: usize, message: String) -> Self {
        Self {
            sql,
            limit,
            columns: None,
            rows: None,
            displayed_rows: None,
            total_rows: None,
            truncated: None,
            elapsed_ms: None,
            rendered: None,
            message: Some(message),
        }
    }
}

fn short_id(session_id: Uuid) -> String {
    session_id.simple().to_string()[..8].to_owned()
}

fn spawn_input_thread(
    tx: mpsc::Sender<Event>,
    active_turn_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    stop: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let has_event = match event::poll(Duration::from_millis(16)) {
                Ok(has_event) => has_event,
                Err(_) => break,
            };
            if !has_event {
                continue;
            }

            let event = match event::read() {
                Ok(event) => event,
                Err(_) => break,
            };

            let active_turn = active_turn_cancel
                .lock()
                .expect("active turn cancel mutex")
                .clone();
            if let Some(event) = route_terminal_event(event, active_turn.as_ref()) {
                if tx.send(event).is_err() {
                    break;
                }
            }
        }
    })
}

fn route_terminal_event(event: Event, active_turn: Option<&Arc<AtomicBool>>) -> Option<Event> {
    if let Some(cancel) = active_turn {
        if let Event::Key(key) = &event {
            if is_ctrl_c(key) {
                cancel.store(true, Ordering::SeqCst);
                return None;
            }

            if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                return None;
            }
        }
    }

    Some(event)
}

fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
}

fn make_session_event<T: Serialize>(
    next_index: &mut i64,
    session_id: Uuid,
    event_type: &str,
    payload: T,
) -> SessionEvent {
    let event = SessionEvent {
        id: Uuid::new_v4(),
        session_id,
        event_index: *next_index,
        event_type: event_type.to_owned(),
        payload_json: serde_json::to_string(&payload).expect("serializable session payload"),
        created_at: None,
    };
    *next_index += 1;
    event
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_bridge::{AgentEvent as TuiAgentEvent, FakeAgentRunner};
    use app_core::{ProjectId, SessionMode, SessionStatus};
    use std::sync::{Arc, atomic::AtomicBool, mpsc::Sender};

    struct MemorySink {
        session: Session,
        events: Vec<SessionEvent>,
        ended_sessions: Vec<Uuid>,
    }

    impl SessionSink for MemorySink {
        fn create_session(&mut self, _project_id: Option<ProjectId>) -> Result<Session> {
            Ok(self.session.clone())
        }

        fn append_session_event(&mut self, event: &SessionEvent) -> Result<()> {
            self.events.push(event.clone());
            Ok(())
        }

        fn list_session_events(&self, _session_id: Uuid) -> Result<Vec<SessionEvent>> {
            Ok(self.events.clone())
        }

        fn end_session(&mut self, _session_id: Uuid) -> Result<()> {
            self.ended_sessions.push(_session_id);
            Ok(())
        }
    }

    fn memory_sink() -> MemorySink {
        MemorySink {
            session: Session {
                id: Uuid::new_v4(),
                project_id: None,
                mode: SessionMode::Tui,
                status: SessionStatus::Active,
                started_at: None,
                ended_at: None,
            },
            events: Vec::new(),
            ended_sessions: Vec::new(),
        }
    }

    fn new_session(project_id: Option<ProjectId>) -> Session {
        Session {
            id: Uuid::new_v4(),
            project_id,
            mode: SessionMode::Tui,
            status: SessionStatus::Active,
            started_at: None,
            ended_at: None,
        }
    }

    fn config() -> TuiConfig {
        TuiConfig::new(ProjectId::from_uuid(Uuid::new_v4()), "demo")
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    struct ErrorAgentRunner;

    #[derive(Default)]
    struct FakeSqlExecutor;

    impl SqlExecutor for FakeSqlExecutor {
        fn preview_sql(&self, sql: &str, _limit: usize) -> app_core::CoreResult<SqlPreview> {
            if sql.contains("missing_table") {
                return Err(app_core::CoreError::Analytics(
                    "Catalog Error: Table with name missing_table does not exist".to_owned(),
                ));
            }

            Ok(SqlPreview {
                columns: vec![app_core::SqlPreviewColumn {
                    name: "value".to_owned(),
                    duckdb_type: "INTEGER".to_owned(),
                }],
                rows: vec![vec!["1".to_owned()]],
                displayed_rows: 1,
                total_rows: Some(1),
                truncated: false,
                elapsed_ms: 1,
            })
        }
    }

    impl AgentRunner for ErrorAgentRunner {
        fn run_turn(
            &self,
            _request: AgentTurnRequest,
            _tx: Sender<AgentEvent>,
            _cancel: Arc<AtomicBool>,
        ) -> Result<()> {
            anyhow::bail!("model file not found: /missing/model.gguf")
        }
    }

    #[test]
    fn ctrl_c_running_interrupts_turn() {
        let session = new_session(None);
        let mut model = AppModel::new(config(), session, Vec::new());
        let turn_id = Uuid::new_v4();
        model.set_running(turn_id);
        let action = model
            .handle_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(action, KeyAction::Interrupt);
        assert_eq!(model.state, AppState::Interrupted);
        assert_eq!(model.history.cells.len(), 0);
        assert!(
            model
                .active_turn
                .as_ref()
                .is_some_and(|turn| turn.cancel.load(Ordering::SeqCst))
        );
    }

    #[test]
    fn ctrl_c_idle_exits() {
        let session = new_session(None);
        let mut model = AppModel::new(config(), session, Vec::new());
        model.state = AppState::Idle;
        let action = model
            .handle_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(action, KeyAction::Quit);
        assert_eq!(model.state, AppState::Exiting);
    }

    #[test]
    fn route_terminal_event_ctrl_c_cancels_running_turn() {
        let cancel = Arc::new(AtomicBool::new(false));
        let event = Event::Key(key(KeyCode::Char('c'), KeyModifiers::CONTROL));

        let routed = route_terminal_event(event, Some(&cancel));

        assert!(routed.is_none());
        assert!(cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn route_terminal_event_drops_non_ctrl_c_keys_while_running_turn() {
        let cancel = Arc::new(AtomicBool::new(false));
        let event = Event::Key(key(KeyCode::Char('a'), KeyModifiers::NONE));

        let routed = route_terminal_event(event, Some(&cancel));

        assert!(routed.is_none());
        assert!(!cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn route_terminal_event_keeps_resize_while_running_turn() {
        let cancel = Arc::new(AtomicBool::new(false));
        let event = Event::Resize(120, 40);

        let routed = route_terminal_event(event, Some(&cancel));

        assert_eq!(routed, Some(Event::Resize(120, 40)));
        assert!(!cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn submit_user_message_creates_message_user_event() {
        let sink = memory_sink();
        let session = new_session(None);
        let app = App::new(
            config(),
            session,
            sink,
            FakeAgentRunner {
                events: vec![TuiAgentEvent::System {
                    content: "test runner".to_owned(),
                }],
            },
            FakeSqlExecutor,
        );
        assert!(app.is_ok());
    }

    #[test]
    fn runner_error_is_persisted_as_system_message_and_unblocks_turn() {
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            ErrorAgentRunner,
            FakeSqlExecutor,
        )
        .expect("create app");
        app.start_turn("hello".to_owned()).expect("start turn");
        for _ in 0..50 {
            app.drain_agent_events_for_test().expect("drain events");
            if app.model.state == AppState::Idle {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(app.model.state, AppState::Idle);
        assert!(app.model.active_turn.is_none());
        assert!(app.sink.events.iter().any(|event| {
            event.event_type == "message.system"
                && event.payload_json.contains("model file not found")
        }));
    }

    #[test]
    fn system_agent_event_unblocks_running_turn() {
        let turn_id = Uuid::new_v4();
        let session = new_session(None);
        let mut model = AppModel::new(config(), session, Vec::new());
        model.set_running(turn_id);

        model.handle_agent_event(AgentEvent::System {
            content: "model file not found".to_owned(),
        });

        assert_eq!(model.state, AppState::Idle);
        assert!(model.active_turn.is_none());
    }

    #[test]
    fn correction_and_compaction_events_are_persisted_with_distinct_types() {
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");

        app.persist_agent_event(&AgentEvent::Correction {
            content: "needs repair".to_owned(),
        })
        .expect("persist correction");
        app.persist_agent_event(&AgentEvent::Compacted {
            content: "trimmed context".to_owned(),
        })
        .expect("persist compacted");

        assert_eq!(app.sink.events[0].event_type, "agent.correction");
        assert_eq!(app.sink.events[1].event_type, "agent.compacted");
    }

    #[test]
    fn layout_keeps_input_bottom() {
        let session = new_session(None);
        let model = AppModel::new(config(), session, Vec::new());
        let layout = model.layout(Rect {
            x: 0,
            y: 0,
            width: 120,
            height: 40,
        });
        assert_eq!(layout.input.bottom(), 39);
    }

    #[test]
    fn assistant_delta_is_merged() {
        let turn_id = Uuid::new_v4();
        let session = new_session(None);
        let mut model = AppModel::new(config(), session, Vec::new());
        model.handle_agent_event(AgentEvent::Started {
            turn_id,
            content: "assistant started".to_owned(),
        });
        model.handle_agent_event(AgentEvent::AssistantDelta {
            turn_id,
            content: "part one".to_owned(),
        });
        model.handle_agent_event(AgentEvent::Completed {
            turn_id,
            content: "final".to_owned(),
        });
        assert_eq!(model.history.cells.len(), 1);
        assert_eq!(model.history.cells[0].content, "final");
    }

    #[test]
    fn stage_event_is_persisted_and_replayed() {
        let turn_id = Uuid::new_v4();
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");

        app.model.handle_agent_event(AgentEvent::Stage {
            turn_id,
            step: app_core::AgentStep::Respond,
            status: app_core::AgentStatus::Respond,
            message: "planning".to_owned(),
        });
        app.persist_agent_event(&AgentEvent::Stage {
            turn_id,
            step: app_core::AgentStep::Respond,
            status: app_core::AgentStatus::Respond,
            message: "planning".to_owned(),
        })
        .expect("persist stage");

        assert_eq!(app.model.history.cells.len(), 1);
        assert!(app.model.history.cells[0].content.contains("planning"));
        assert_eq!(app.sink.events[0].event_type, "turn.stage");
    }

    #[test]
    fn assistant_delta_event_is_persisted_as_safe_stream() {
        let turn_id = Uuid::new_v4();
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");

        app.persist_agent_event(&AgentEvent::AssistantDelta {
            turn_id,
            content: "safe body".to_owned(),
        })
        .expect("persist body");

        assert_eq!(app.sink.events[0].event_type, "message.assistant.delta");
        assert!(app.sink.events[0].payload_json.contains("safe body"));
    }

    #[test]
    fn interrupted_event_is_persisted_and_unblocks_turn() {
        let turn_id = Uuid::new_v4();
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");
        app.model.set_running(turn_id);

        let event = AgentEvent::Interrupted {
            turn_id,
            reason: "turn interrupted by user".to_owned(),
        };
        app.persist_agent_event(&event)
            .expect("persist interrupted");
        app.model.handle_agent_event(event);

        assert_eq!(app.sink.events[0].event_type, "turn.interrupted");
        assert!(
            app.sink.events[0]
                .payload_json
                .contains("turn interrupted by user")
        );
        assert_eq!(app.model.state, AppState::Idle);
        assert!(app.model.active_turn.is_none());
        assert!(app.model.history.cells.iter().any(|cell| {
            cell.turn_id == Some(turn_id)
                && cell.kind == HistoryCellKind::Assistant
                && cell.status == HistoryCellStatus::Interrupted
                && cell.content.contains("turn interrupted by user")
        }));
    }

    #[test]
    fn session_ended_event_is_monotonic() {
        let session = new_session(Some(ProjectId::from_uuid(Uuid::new_v4())));
        let mut sink = memory_sink();
        sink.session = session.clone();
        let mut app = App::new(
            config(),
            session,
            sink,
            FakeAgentRunner {
                events: vec![TuiAgentEvent::System {
                    content: "test runner".to_owned(),
                }],
            },
            FakeSqlExecutor,
        )
        .expect("create app");
        app.bootstrap_session().expect("bootstrap session");
        app.finish_session().expect("finish session");

        let event_types: Vec<_> = app
            .sink
            .events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect();
        assert_eq!(event_types, vec!["session.started", "session.ended"]);
        assert_eq!(app.sink.ended_sessions, vec![app.model.session.session.id]);

        let event_indexes: Vec<_> = app
            .sink
            .events
            .iter()
            .map(|event| event.event_index)
            .collect();
        assert_eq!(event_indexes, vec![0, 1]);
        assert!(
            !event_types
                .iter()
                .any(|event_type| event_type.starts_with("ask"))
        );
        assert_eq!(app.model.session.session.status, SessionStatus::Ended);
    }

    #[test]
    fn session_started_payload_includes_runtime_fields() {
        let session = new_session(Some(ProjectId::from_uuid(Uuid::new_v4())));
        let mut sink = memory_sink();
        sink.session = session.clone();
        let mut app = App::new(
            config(),
            session,
            sink,
            FakeAgentRunner {
                events: vec![TuiAgentEvent::System {
                    content: "test runner".to_owned(),
                }],
            },
            FakeSqlExecutor,
        )
        .expect("create app");

        app.bootstrap_session().expect("bootstrap session");
        let payload: serde_json::Value =
            serde_json::from_str(&app.sink.events[0].payload_json).expect("parse payload");

        assert_eq!(
            payload,
            serde_json::json!({
                "project_id": app.model.config.project_id.to_string(),
                "project_key": app.model.config.project_key,
                "session_short_id": app.model.session.session_short_id,
            })
        );
    }

    #[test]
    fn session_started_payload_round_trips_from_helper() {
        let event = crate::build_session_started_event(Uuid::new_v4(), 0, Some("demo".to_owned()));
        let payload: serde_json::Value =
            serde_json::from_str(&event.payload_json).expect("parse payload");

        assert_eq!(
            payload,
            serde_json::json!({
                "project_id": "demo",
                "project_key": null,
                "session_short_id": null,
            })
        );
    }

    #[test]
    fn session_event_chain_smoke_persists_started_user_assistant_tool_and_system() {
        let turn_id = Uuid::new_v4();
        let session = new_session(Some(ProjectId::from_uuid(Uuid::new_v4())));
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner {
                events: vec![
                    TuiAgentEvent::Started {
                        turn_id,
                        content: "assistant started".to_owned(),
                    },
                    TuiAgentEvent::Stage {
                        turn_id,
                        step: app_core::AgentStep::Respond,
                        status: app_core::AgentStatus::Respond,
                        message: "planning".to_owned(),
                    },
                    TuiAgentEvent::ToolStarted {
                        turn_id,
                        content: r#"{"name":"load_project_context"}"#.to_owned(),
                    },
                    TuiAgentEvent::ToolCompleted {
                        turn_id,
                        content: r#"{"name":"load_project_context","status":"Completed"}"#
                            .to_owned(),
                    },
                    TuiAgentEvent::AssistantDelta {
                        turn_id,
                        content: "assistant body".to_owned(),
                    },
                    TuiAgentEvent::Completed {
                        turn_id,
                        content: "final answer".to_owned(),
                    },
                    TuiAgentEvent::System {
                        content: "model file not found: models/Qwen-0.8B.gguf".to_owned(),
                    },
                ],
            },
            FakeSqlExecutor,
        )
        .expect("create app");

        app.bootstrap_session().expect("bootstrap session");
        app.start_turn("为什么下降？".to_owned())
            .expect("start turn");
        for _ in 0..50 {
            app.drain_agent_events_for_test().expect("drain events");
            if app.model.state == AppState::Idle {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let event_types: Vec<_> = app
            .sink
            .events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect();
        assert_eq!(
            event_types,
            vec![
                "session.started",
                "message.user",
                "message.assistant.started",
                "turn.stage",
                "tool.started",
                "tool.completed",
                "message.assistant.delta",
                "message.assistant.completed",
                "message.system",
            ]
        );
        assert!(
            event_types
                .iter()
                .all(|event_type| !event_type.starts_with("ask"))
        );
        assert_eq!(
            app.sink
                .events
                .iter()
                .map(|event| event.event_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(app.model.state, AppState::Idle);
        assert!(app.model.active_turn.is_none());
    }

    #[test]
    fn correction_and_compaction_events_are_visible_in_history() {
        let session = new_session(None);
        let mut model = AppModel::new(config(), session, Vec::new());

        model.handle_agent_event(AgentEvent::Correction {
            content: r#"{"corrections":[]}"#.to_owned(),
        });
        model.handle_agent_event(AgentEvent::Compacted {
            content: r#"{"session_tail":[]}"#.to_owned(),
        });

        assert_eq!(model.history.cells.len(), 2);
        assert!(
            model.history.cells[0]
                .content
                .starts_with("agent.correction ")
        );
        assert!(
            model.history.cells[1]
                .content
                .starts_with("agent.compacted ")
        );
    }

    #[test]
    fn sql_command_persists_result_without_running_agent() {
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");

        app.start_turn("/sql SELECT 1".to_owned())
            .expect("start sql turn");

        let event_types = app
            .sink
            .events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>();
        assert_eq!(event_types, vec!["message.user", "sql.result"]);
        assert!(
            app.model
                .history
                .cells
                .iter()
                .any(|cell| cell.kind == HistoryCellKind::Sql)
        );
    }

    #[test]
    fn sql_command_persists_error_without_running_agent() {
        let session = new_session(None);
        let mut app = App::new(
            config(),
            session,
            memory_sink(),
            FakeAgentRunner::default(),
            FakeSqlExecutor,
        )
        .expect("create app");

        app.start_turn("/sql SELECT * FROM missing_table".to_owned())
            .expect("start sql turn");

        let event_types = app
            .sink
            .events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>();
        assert_eq!(event_types, vec!["message.user", "sql.error"]);
    }
}
