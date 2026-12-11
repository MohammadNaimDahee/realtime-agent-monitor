//! Dashboard state and keyboard handling. No I/O: keys go in, [`Action`]s come out, and data
//! arrives as [`Update`]s from the sync task, so all of it is unit-testable.

use super::format::{project_name, sanitize};
use fleetperch_core::{Attention, Event, Session};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Sessions,
    Inbox,
    Timeline,
}

impl Pane {
    fn next(self) -> Self {
        match self {
            Self::Sessions => Self::Inbox,
            Self::Inbox => Self::Timeline,
            Self::Timeline => Self::Sessions,
        }
    }
    fn prev(self) -> Self {
        match self {
            Self::Sessions => Self::Timeline,
            Self::Inbox => Self::Sessions,
            Self::Timeline => Self::Inbox,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionAction {
    Resolve,
    Dismiss,
}

impl AttentionAction {
    pub fn path_segment(self) -> &'static str {
        match self {
            Self::Resolve => "resolve",
            Self::Dismiss => "dismiss",
        }
    }
    pub fn past_tense(self) -> &'static str {
        match self {
            Self::Resolve => "Resolved",
            Self::Dismiss => "Dismissed",
        }
    }
}

/// Requests from the UI to the sync task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Follow this session's timeline.
    Open(String),
    SetAttention {
        id: String,
        action: AttentionAction,
    },
    Refresh,
}

/// What a key press asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Send(Command),
}

/// Data and connection news from the sync task.
#[derive(Debug)]
pub enum Update {
    Data {
        sessions: Vec<Session>,
        attention: Vec<Attention>,
    },
    Timeline {
        session_id: String,
        events: Vec<Event>,
    },
    /// Whether the live WebSocket feed is connected.
    Live(bool),
    /// The daemon could not be reached or answered with an error.
    Error(String),
    Notice(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Filter,
}

pub struct App {
    pub sessions: Vec<Session>,
    pub attention: Vec<Attention>,
    pub timeline: Vec<Event>,
    pub focus: Pane,
    pub mode: Mode,
    pub filter: String,
    /// Selections are kept by id so they survive reordering on refresh.
    pub selected_session: Option<String>,
    pub selected_attention: Option<String>,
    pub open_session: Option<String>,
    /// Lines scrolled up from the newest timeline entry; 0 follows new activity.
    pub timeline_offset: usize,
    pub live: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub loaded: bool,
    pub endpoint: String,
    agent_names: HashMap<String, String>,
}

impl App {
    pub fn new(endpoint: String, agent_names: HashMap<String, String>) -> Self {
        Self {
            sessions: Vec::new(),
            attention: Vec::new(),
            timeline: Vec::new(),
            focus: Pane::Sessions,
            mode: Mode::Normal,
            filter: String::new(),
            selected_session: None,
            selected_attention: None,
            open_session: None,
            timeline_offset: 0,
            live: false,
            error: None,
            notice: None,
            loaded: false,
            endpoint,
            agent_names,
        }
    }

    pub fn agent_name(&self, id: &str) -> String {
        self.agent_names
            .get(id)
            .cloned()
            .unwrap_or_else(|| sanitize(id))
    }

    fn matches(&self, haystack: &[&str]) -> bool {
        if self.filter.is_empty() {
            return true;
        }
        let needle = self.filter.to_lowercase();
        haystack.iter().any(|h| h.to_lowercase().contains(&needle))
    }

    pub fn visible_sessions(&self) -> Vec<&Session> {
        self.sessions
            .iter()
            .filter(|s| {
                let agent = self.agent_name(&s.agent);
                let project = project_name(s.cwd.as_deref());
                self.matches(&[
                    &agent,
                    &s.agent,
                    &project,
                    s.git_branch.as_deref().unwrap_or(""),
                    s.model.as_deref().unwrap_or(""),
                    s.title.as_deref().unwrap_or(""),
                    s.status.as_str(),
                ])
            })
            .collect()
    }

    pub fn visible_attention(&self) -> Vec<&Attention> {
        self.attention
            .iter()
            .filter(|a| {
                let agent = self.agent_name(&a.agent);
                let project = self
                    .sessions
                    .iter()
                    .find(|s| s.id == a.session_id)
                    .map(|s| project_name(s.cwd.as_deref()))
                    .unwrap_or_default();
                self.matches(&[&agent, &a.title, &a.detail, a.severity.as_str(), &project])
            })
            .collect()
    }

    pub fn session_index(&self) -> Option<usize> {
        let id = self.selected_session.as_deref()?;
        self.visible_sessions().iter().position(|s| s.id == id)
    }

    pub fn attention_index(&self) -> Option<usize> {
        let id = self.selected_attention.as_deref()?;
        self.visible_attention().iter().position(|a| a.id == id)
    }

    pub fn open_session_info(&self) -> Option<&Session> {
        let id = self.open_session.as_deref()?;
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Keep each selection on a visible row: the same id if still there, else the first row.
    fn fix_selection(&mut self) {
        if self.session_index().is_none() {
            self.selected_session = self.visible_sessions().first().map(|s| s.id.clone());
        }
        if self.attention_index().is_none() {
            self.selected_attention = self.visible_attention().first().map(|a| a.id.clone());
        }
    }

    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Data {
                sessions,
                attention,
            } => {
                self.sessions = sessions;
                self.attention = attention;
                self.loaded = true;
                self.error = None;
                self.fix_selection();
            }
            Update::Timeline { session_id, events } => {
                if self.open_session.as_deref() == Some(session_id.as_str()) {
                    self.timeline = events;
                }
            }
            Update::Live(on) => self.live = on,
            Update::Error(e) => self.error = Some(e),
            Update::Notice(n) => self.notice = Some(n),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        match self.mode {
            Mode::Filter => {
                self.filter_key(key.code);
                Action::None
            }
            Mode::Normal => self.normal_key(key.code),
        }
    }

    fn filter_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Enter => self.mode = Mode::Normal,
            KeyCode::Esc => {
                self.filter.clear();
                self.mode = Mode::Normal;
            }
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Char(c) if !c.is_control() => self.filter.push(c),
            _ => {}
        }
        self.fix_selection();
    }

    fn normal_key(&mut self, code: KeyCode) -> Action {
        self.notice = None;
        match code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.prev(),
            KeyCode::Char('/') => self.mode = Mode::Filter,
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.fix_selection();
                } else if self.focus == Pane::Timeline {
                    self.focus = Pane::Sessions;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::PageDown => self.move_by(10),
            KeyCode::PageUp => self.move_by(-10),
            KeyCode::Char('g') | KeyCode::Home => self.move_by(isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.move_by(isize::MAX / 2),
            KeyCode::Enter => return self.open_selected(),
            KeyCode::Char('r') => return self.attention_action(AttentionAction::Resolve),
            KeyCode::Char('d') => return self.attention_action(AttentionAction::Dismiss),
            KeyCode::Char('R') => return Action::Send(Command::Refresh),
            _ => {}
        }
        Action::None
    }

    fn move_by(&mut self, delta: isize) {
        match self.focus {
            Pane::Sessions => {
                let ids: Vec<String> = self
                    .visible_sessions()
                    .iter()
                    .map(|s| s.id.clone())
                    .collect();
                let idx = step(self.session_index(), delta, ids.len());
                self.selected_session = idx.map(|i| ids[i].clone());
            }
            Pane::Inbox => {
                let ids: Vec<String> = self
                    .visible_attention()
                    .iter()
                    .map(|a| a.id.clone())
                    .collect();
                let idx = step(self.attention_index(), delta, ids.len());
                self.selected_attention = idx.map(|i| ids[i].clone());
            }
            // Down moves toward the newest entry (offset 0), up scrolls back in time.
            Pane::Timeline => {
                let max = self.timeline.len().saturating_sub(1);
                let next = self.timeline_offset as isize - delta;
                self.timeline_offset = next.clamp(0, max as isize) as usize;
            }
        }
    }

    fn open_selected(&mut self) -> Action {
        let id = match self.focus {
            Pane::Sessions => self.selected_session.clone(),
            Pane::Inbox => self.attention_index().and_then(|i| {
                self.visible_attention()
                    .get(i)
                    .map(|a| a.session_id.clone())
            }),
            Pane::Timeline => None,
        };
        let Some(id) = id else {
            return Action::None;
        };
        if self.focus == Pane::Inbox {
            self.selected_session = Some(id.clone());
        }
        if self.open_session.as_deref() != Some(id.as_str()) {
            self.timeline.clear();
            self.timeline_offset = 0;
        }
        self.open_session = Some(id.clone());
        self.focus = Pane::Timeline;
        Action::Send(Command::Open(id))
    }

    fn attention_action(&mut self, action: AttentionAction) -> Action {
        if self.focus != Pane::Inbox {
            self.notice = Some("Switch to the inbox (Tab) to resolve or dismiss.".into());
            return Action::None;
        }
        match self.selected_attention.clone() {
            Some(id) if self.attention_index().is_some() => {
                Action::Send(Command::SetAttention { id, action })
            }
            _ => Action::None,
        }
    }
}

/// Move a selection within `len` rows, clamping at the ends. No rows → no selection.
fn step(current: Option<usize>, delta: isize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let cur = current.unwrap_or(0) as isize;
    Some(cur.saturating_add(delta).clamp(0, len as isize - 1) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_core::{AttentionStatus, SessionStatus, Severity};

    fn session(id: &str, cwd: &str, branch: &str) -> Session {
        Session {
            id: id.into(),
            agent: "claude_code".into(),
            agent_version: None,
            model: Some("opus".into()),
            cwd: Some(cwd.into()),
            git_branch: Some(branch.into()),
            title: None,
            source_path: None,
            status: SessionStatus::Working,
            started_at: 0,
            last_event_at: 0,
            event_count: 0,
            tokens_in: 0,
            tokens_out: 0,
            cache_read: 0,
            cache_write: 0,
            context_tokens: 0,
            open_attention: 0,
        }
    }

    fn attention(id: &str, session_id: &str, title: &str) -> Attention {
        Attention {
            id: id.into(),
            session_id: session_id.into(),
            event_id: "e".into(),
            agent: "claude_code".into(),
            rule_id: "r".into(),
            severity: Severity::High,
            title: title.into(),
            detail: String::new(),
            ts: 0,
            status: AttentionStatus::Open,
            auto_resolve: false,
        }
    }

    fn app() -> App {
        let names = HashMap::from([("claude_code".to_owned(), "Claude Code".to_owned())]);
        let mut a = App::new("127.0.0.1:1".into(), names);
        a.apply(Update::Data {
            sessions: vec![
                session("s1", "/w/alpha", "main"),
                session("s2", "/w/beta", "feat/x"),
                session("s3", "/w/gamma", "main"),
            ],
            attention: vec![
                attention("a1", "s2", "Risky command"),
                attention("a2", "s3", "Waiting"),
            ],
        });
        a
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::from(c)
    }

    #[test]
    fn selects_first_rows_and_moves_with_clamping() {
        let mut a = app();
        assert_eq!(a.selected_session.as_deref(), Some("s1"));
        assert_eq!(a.selected_attention.as_deref(), Some("a1"));
        a.handle_key(key(KeyCode::Char('j')));
        a.handle_key(key(KeyCode::Down));
        a.handle_key(key(KeyCode::Down));
        assert_eq!(a.selected_session.as_deref(), Some("s3"));
        a.handle_key(key(KeyCode::Char('g')));
        assert_eq!(a.selected_session.as_deref(), Some("s1"));
    }

    #[test]
    fn selection_follows_id_across_refresh() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('j')));
        assert_eq!(a.selected_session.as_deref(), Some("s2"));
        a.apply(Update::Data {
            sessions: vec![
                session("s2", "/w/beta", "x"),
                session("s1", "/w/alpha", "main"),
            ],
            attention: vec![],
        });
        assert_eq!(a.session_index(), Some(0));
        assert_eq!(a.selected_attention, None);
    }

    #[test]
    fn filter_narrows_both_lists() {
        let mut a = app();
        a.handle_key(key(KeyCode::Char('/')));
        assert_eq!(a.mode, Mode::Filter);
        for c in "beta".chars() {
            a.handle_key(key(KeyCode::Char(c)));
        }
        // 'q' while typing is text, not quit.
        assert_eq!(a.handle_key(key(KeyCode::Char('q'))), Action::None);
        a.handle_key(key(KeyCode::Backspace));
        a.handle_key(key(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        let ids: Vec<_> = a.visible_sessions().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s2"]);
        assert_eq!(a.selected_session.as_deref(), Some("s2"));
        // Attention matches through the session's project name.
        let att: Vec<_> = a
            .visible_attention()
            .iter()
            .map(|x| x.id.as_str())
            .collect();
        assert_eq!(att, ["a1"]);
        a.handle_key(key(KeyCode::Esc));
        assert_eq!(a.visible_sessions().len(), 3);
    }

    #[test]
    fn enter_opens_session_and_inbox_opens_its_session() {
        let mut a = app();
        assert_eq!(
            a.handle_key(key(KeyCode::Enter)),
            Action::Send(Command::Open("s1".into()))
        );
        assert_eq!(a.focus, Pane::Timeline);
        a.handle_key(key(KeyCode::Tab));
        assert_eq!(a.focus, Pane::Sessions);
        a.handle_key(key(KeyCode::Tab));
        a.handle_key(key(KeyCode::Char('j')));
        assert_eq!(
            a.handle_key(key(KeyCode::Enter)),
            Action::Send(Command::Open("s3".into()))
        );
        assert_eq!(a.selected_session.as_deref(), Some("s3"));
    }

    #[test]
    fn resolve_and_dismiss_need_inbox_focus() {
        let mut a = app();
        assert_eq!(a.handle_key(key(KeyCode::Char('r'))), Action::None);
        assert!(a.notice.is_some());
        a.handle_key(key(KeyCode::Tab));
        assert_eq!(
            a.handle_key(key(KeyCode::Char('d'))),
            Action::Send(Command::SetAttention {
                id: "a1".into(),
                action: AttentionAction::Dismiss
            })
        );
        assert_eq!(a.handle_key(key(KeyCode::Char('q'))), Action::Quit);
    }

    #[test]
    fn timeline_ignores_stale_session_and_scrolls_back() {
        let mut a = app();
        a.handle_key(key(KeyCode::Enter));
        a.apply(Update::Timeline {
            session_id: "other".into(),
            events: vec![],
        });
        assert!(a.timeline.is_empty());
        let ev = |i: i64| Event {
            id: format!("e{i}"),
            session_id: "s1".into(),
            agent: "claude_code".into(),
            parent_id: None,
            ts: i,
            kind: fleetperch_core::EventKind::Prompt,
            summary: "hi".into(),
            payload: serde_json::Value::Null,
            severity: Severity::None,
            seq: i,
        };
        a.apply(Update::Timeline {
            session_id: "s1".into(),
            events: (0..5).map(ev).collect(),
        });
        assert_eq!(a.timeline.len(), 5);
        a.handle_key(key(KeyCode::Up));
        a.handle_key(key(KeyCode::PageUp));
        assert_eq!(a.timeline_offset, 4);
        a.handle_key(key(KeyCode::End));
        assert_eq!(a.timeline_offset, 0);
    }

    #[test]
    fn unknown_agents_fall_back_to_sanitized_id() {
        let a = app();
        assert_eq!(a.agent_name("claude_code"), "Claude Code");
        assert_eq!(a.agent_name("new\x1b[1magent"), "newagent");
    }
}
