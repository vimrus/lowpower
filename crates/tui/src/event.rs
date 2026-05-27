#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEvent {
    SessionStarted,
    SessionEnded,
    UserMessage,
    SystemMessage,
}
