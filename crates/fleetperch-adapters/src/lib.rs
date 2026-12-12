//! Agent adapters. Each one turns an agent's raw records (session-log lines, hook payloads)
//! into normalized [`fleetperch_core::Batch`]es. Adapters must never panic on input:
//! unknown or malformed records are skipped.

pub mod aider;
pub mod claude_code;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod gemini;
pub mod opencode;
pub mod otlp;
mod util;

use fleetperch_core::Batch;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Tools available in one session: the main agent's, and each subagent run's (by run id).
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct SessionTools {
    pub main: Vec<String>,
    pub runs: BTreeMap<String, Vec<String>>,
}

pub trait Adapter: Send + Sync {
    /// Stable identifier, used as the `agent` field and in `fleetperch hook <id>`.
    fn id(&self) -> &'static str;

    /// Human name for the UI and docs.
    fn display_name(&self) -> &'static str;

    /// Directories containing session logs to tail (may not exist).
    fn log_roots(&self) -> Vec<PathBuf>;

    /// Whether a file under a root is a session log this adapter parses.
    fn is_log_file(&self, path: &Path) -> bool;

    /// Parse one complete line of a session log. `ctx` is per-file state persisted
    /// across restarts (starts as `Value::Null`).
    fn parse_line(&self, path: &Path, line: &str, ctx: &mut Value) -> Batch;

    /// Called after the complete lines of one read of `path` were parsed, so an adapter whose
    /// records span several lines can emit what it knows is complete (Aider writes each
    /// message in one go). Default: nothing.
    fn end_of_read(&self, _path: &Path, _ctx: &mut Value) -> Batch {
        Batch::default()
    }

    /// The per-file context to start a file with when it is first read (or read again from
    /// the start). `since` is the start of the import window (epoch ms): an adapter whose
    /// files hold many sessions (Aider) skips the ones that started before it. Default: none.
    fn initial_context(&self, _since: Option<i64>) -> Value {
        Value::Null
    }

    /// File names this agent keeps inside each project folder instead of under
    /// [`Adapter::log_roots`] (Aider's `.aider.chat.history.md`). The daemon looks for them in
    /// known project folders. Empty for agents with a central log folder.
    fn project_log_names(&self) -> &'static [&'static str] {
        &[]
    }

    /// Handle a hook payload sent by the agent through `fleetperch hook <id>`.
    fn handle_hook(&self, _payload: &Value, _now: i64) -> Batch {
        Batch::default()
    }

    /// Subagents the user has defined for this agent (e.g. `~/.claude/agents/*.md`), so they can
    /// be switched off before they first run. Subagents seen in logs are listed separately.
    fn known_subagents(&self) -> Vec<String> {
        Vec::new()
    }

    /// Subagents defined inside one project (e.g. `<project>/.claude/agents/*.md`).
    fn project_subagents(&self, _project: &std::path::Path) -> Vec<String> {
        Vec::new()
    }

    /// The tools the agent (and each subagent run) had available in one session, as its logs
    /// record them; `None` when this agent's logs don't say. Only tool names are read.
    fn session_tools(&self, _source: &Path) -> Option<SessionTools> {
        None
    }

    /// Whether the agent appears to be installed on this machine.
    fn detect(&self) -> bool {
        self.log_roots()
            .iter()
            .any(|p| p.parent().is_some_and(Path::exists))
    }
}

/// When set, `all()` returns only these adapters for the rest of the process.
static ONLY: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

/// Limit `all()` to the adapters with these ids, for the rest of this process. `fleetperch demo`
/// uses it so a demo monitor reads only its own sample logs, never the user's real agents.
pub fn restrict_to(ids: &[&'static str]) {
    let _ = ONLY.set(ids.to_vec());
}

/// All built-in adapters (or only those passed to `restrict_to`).
pub fn all() -> Vec<Box<dyn Adapter>> {
    let all: Vec<Box<dyn Adapter>> = vec![
        Box::new(claude_code::ClaudeCode::default()),
        Box::new(codex::Codex::default()),
        Box::new(copilot::Copilot::default()),
        Box::new(opencode::OpenCode::default()),
        Box::new(gemini::Gemini::default()),
        Box::new(cursor::Cursor),
        Box::new(aider::Aider),
    ];
    match ONLY.get() {
        Some(only) => all.into_iter().filter(|a| only.contains(&a.id())).collect(),
        None => all,
    }
}

pub fn by_id(id: &str) -> Option<Box<dyn Adapter>> {
    all().into_iter().find(|a| a.id() == id)
}
