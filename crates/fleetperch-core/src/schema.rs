//! The normalized model every adapter produces. This is FleetPerch's public contract:
//! change it only through the `event-schema-change` procedure.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped whenever the serialized shape of the types below changes.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SessionStart,
    Prompt,
    AssistantMessage,
    Thinking,
    ToolCall,
    ToolResult,
    CommandExec,
    FileEdit,
    McpCall,
    SubagentStart,
    SubagentStop,
    PermissionRequest,
    Error,
    /// Token accounting; not shown in timelines. Counted into session totals exactly once.
    Usage,
    /// The agent finished its turn and is waiting for the user.
    Idle,
    SessionEnd,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionStart => "session_start",
            Self::Prompt => "prompt",
            Self::AssistantMessage => "assistant_message",
            Self::Thinking => "thinking",
            Self::ToolCall => "tool_call",
            Self::ToolResult => "tool_result",
            Self::CommandExec => "command_exec",
            Self::FileEdit => "file_edit",
            Self::McpCall => "mcp_call",
            Self::SubagentStart => "subagent_start",
            Self::SubagentStop => "subagent_stop",
            Self::PermissionRequest => "permission_request",
            Self::Error => "error",
            Self::Usage => "usage",
            Self::Idle => "idle",
            Self::SessionEnd => "session_end",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(Value::String(s.to_owned())).ok()
    }

    /// The session status implied by seeing this event last.
    pub fn implied_status(self) -> Option<SessionStatus> {
        match self {
            Self::PermissionRequest => Some(SessionStatus::Waiting),
            Self::Idle => Some(SessionStatus::Idle),
            Self::SessionEnd => Some(SessionStatus::Ended),
            Self::Usage => None,
            _ => Some(SessionStatus::Working),
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    None,
    Info,
    Warn,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
    pub fn parse(s: &str) -> Self {
        serde_json::from_value(Value::String(s.to_owned())).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    #[default]
    Working,
    /// Blocked on the human (approval / input).
    Waiting,
    Idle,
    Ended,
}

impl SessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
            Self::Ended => "ended",
        }
    }
    pub fn parse(s: &str) -> Self {
        serde_json::from_value(Value::String(s.to_owned())).unwrap_or_default()
    }
}

/// One normalized thing an agent did or received.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Deterministic: derived from agent + source record id (+ block index), so re-ingesting is a no-op.
    pub id: String,
    pub session_id: String,
    pub agent: String,
    /// e.g. the tool_call a tool_result answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Epoch milliseconds.
    pub ts: i64,
    pub kind: EventKind,
    /// One-line human summary (already redacted).
    pub summary: String,
    /// Kind-specific detail (already redacted). Readers must tolerate unknown/missing fields.
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub severity: Severity,
    /// Monotonic insertion sequence assigned by the store (0 before insertion).
    #[serde(default)]
    pub seq: i64,
}

impl Event {
    pub fn new(
        id: impl Into<String>,
        session_id: impl Into<String>,
        agent: impl Into<String>,
        ts: i64,
        kind: EventKind,
        summary: impl Into<String>,
        payload: Value,
    ) -> Self {
        Self {
            id: id.into(),
            session_id: session_id.into(),
            agent: agent.into(),
            parent_id: None,
            ts,
            kind,
            summary: summary.into(),
            payload,
            severity: Severity::None,
            seq: 0,
        }
    }

    pub fn with_parent(mut self, parent: impl Into<String>) -> Self {
        self.parent_id = Some(parent.into());
        self
    }

    pub fn with_severity(mut self, s: Severity) -> Self {
        self.severity = s;
        self
    }
}

/// Token counts carried in a `Usage` event payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input: i64,
    #[serde(default)]
    pub output: i64,
    #[serde(default)]
    pub cache_read: i64,
    #[serde(default)]
    pub cache_write: i64,
    /// Tokens in the context window at this point, when known.
    #[serde(default)]
    pub context: i64,
}

/// Partial session metadata learned by an adapter. `None` fields leave the stored value untouched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPatch {
    pub id: String,
    pub agent: String,
    #[serde(default)]
    pub agent_version: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    /// Only applied if the session has no title yet, unless `replace_title` is set.
    #[serde(default)]
    pub title: Option<String>,
    /// The title is authoritative (e.g. the agent's own generated title) and replaces any existing one.
    #[serde(default)]
    pub replace_title: bool,
    #[serde(default)]
    pub source_path: Option<String>,
    /// Explicit status (from hooks); otherwise derived from events.
    #[serde(default)]
    pub status: Option<SessionStatus>,
    #[serde(default)]
    pub ts: Option<i64>,
}

impl SessionPatch {
    pub fn new(id: impl Into<String>, agent: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            agent: agent.into(),
            ..Default::default()
        }
    }
}

/// What adapters hand to the store.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Batch {
    pub sessions: Vec<SessionPatch>,
    pub events: Vec<Event>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.events.is_empty()
    }
    pub fn extend(&mut self, other: Batch) {
        self.sessions.extend(other.sessions);
        self.events.extend(other.events);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub agent_version: Option<String>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    pub title: Option<String>,
    pub source_path: Option<String>,
    pub status: SessionStatus,
    pub started_at: i64,
    pub last_event_at: i64,
    pub event_count: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub context_tokens: i64,
    pub open_attention: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionStatus {
    Open,
    Resolved,
    Dismissed,
}

impl AttentionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Dismissed => "dismissed",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "resolved" => Self::Resolved,
            "dismissed" => Self::Dismissed,
            _ => Self::Open,
        }
    }
}

/// Something a human should look at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attention {
    pub id: String,
    pub session_id: String,
    pub event_id: String,
    pub agent: String,
    pub rule_id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub ts: i64,
    pub status: AttentionStatus,
    /// Auto-resolves when the session shows further activity (e.g. a permission wait).
    pub auto_resolve: bool,
}

/// Messages pushed to dashboard clients over WebSocket.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum LiveMessage {
    Event(Event),
    Session(Session),
    Attention(Attention),
}
