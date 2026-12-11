//! Cursor adapter (Cursor Agent, now also sold as "Grok Build"; the hook format is unchanged).
//!
//! Source: Cursor Agent hooks, configured in `~/.cursor/hooks.json` as
//! `{"version": 1, "hooks": {"<event>": [{"command": "…"}]}}`. Each hook gets a JSON payload on
//! stdin with the common fields `conversation_id, generation_id, model, hook_event_name,
//! cursor_version, workspace_roots, user_email, transcript_path` plus per-event fields.
//!
//! FleetPerch installs only hooks that cannot block the agent: `sessionStart`, `sessionEnd`,
//! `beforeSubmitPrompt`, `afterAgentResponse`, `afterAgentThought`, `afterShellExecution`,
//! `afterMCPExecution`, `afterFileEdit`, `postToolUseFailure`, `subagentStop` and `stop`.
//! Cursor's permission hooks (`beforeShellExecution`, `beforeMCPExecution`, `beforeReadFile`,
//! `preToolUse`, `subagentStart`) treat a malformed reply as "deny", so they are not used.
//!
//! Cursor also runs Claude Code hooks from `~/.claude/settings.json` (on by default), with Cursor
//! payloads and Claude event names (`Stop`, `UserPromptSubmit`, …). `fleetperch hook
//! claude-code` hands payloads carrying `cursor_version` to this adapter; event IDs hash the
//! payload without its event name, so the same moment seen through both hooks is stored once.
//!
//! There are no hooks for "waiting for your approval" or token usage, and the agent transcript
//! format is undocumented, so neither is read. `user_email` is never stored.
//!
//! Verified against the Cursor hooks reference (docs.grok.com/build/agents-window/hooks,
//! 2026-12-11). Unknown events and fields are ignored.

use crate::util::{cap, one_line, s};
use crate::Adapter;
use fleetperch_core::{fnv64, Batch, Event, EventKind, SessionPatch, SessionStatus};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ID: &str = "cursor";

/// Hook events FleetPerch installs. None of them can block or approve anything.
pub const HOOK_EVENTS: &[&str] = &[
    "sessionStart",
    "sessionEnd",
    "beforeSubmitPrompt",
    "afterAgentResponse",
    "afterAgentThought",
    "afterShellExecution",
    "afterMCPExecution",
    "afterFileEdit",
    "postToolUseFailure",
    "subagentStop",
    "stop",
];

#[derive(Default)]
pub struct Cursor;

/// `~/.cursor`, where Cursor keeps user-level settings and `hooks.json`.
pub fn cursor_home() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".cursor"))
}

/// Whether a hook payload came from Cursor (even when sent through a Claude Code hook).
pub fn is_cursor_payload(p: &Value) -> bool {
    p.get("cursor_version").is_some()
}

/// How `fleetperch hook` answers Cursor for one event, whatever happened (daemon or not).
#[derive(Debug, PartialEq, Eq)]
pub enum HookReply {
    /// Print this JSON and exit 0.
    Print(&'static str),
    /// A permission hook: Cursor denies the action on exit 0 with a reply it doesn't accept,
    /// and lets it through when the hook fails (non-zero exit other than 2). FleetPerch never
    /// installs these, but Cursor may map a Claude Code hook onto one: fail, never deny.
    FailOpen,
}

pub fn hook_reply(event: &str) -> HookReply {
    match canonical_event(event) {
        "beforeSubmitPrompt" => HookReply::Print(r#"{"continue":true}"#),
        "preToolUse"
        | "beforeShellExecution"
        | "beforeMCPExecution"
        | "beforeReadFile"
        | "beforeTabFileRead"
        | "subagentStart" => HookReply::FailOpen,
        _ => HookReply::Print("{}"),
    }
}

/// Cursor's native event name for a native or Claude-style name.
fn canonical_event(event: &str) -> &str {
    match event {
        "UserPromptSubmit" => "beforeSubmitPrompt",
        "Stop" => "stop",
        "SubagentStop" => "subagentStop",
        "SessionStart" => "sessionStart",
        "SessionEnd" => "sessionEnd",
        "PreCompact" => "preCompact",
        "PostToolUse" => "postToolUse",
        "PreToolUse" => "preToolUse",
        other => other,
    }
}

impl Adapter for Cursor {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Cursor"
    }

    /// Hooks only: no session logs are tailed.
    fn log_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn is_log_file(&self, _path: &Path) -> bool {
        false
    }

    fn parse_line(&self, _path: &Path, _line: &str, _ctx: &mut Value) -> Batch {
        Batch::default()
    }

    fn handle_hook(&self, payload: &Value, now: i64) -> Batch {
        parse_hook(payload, now)
    }

    fn detect(&self) -> bool {
        cursor_home().is_some_and(|h| h.exists())
    }
}

/// Deterministic event id: the conversation, the event and a hash of the payload without its
/// event name (identical whether it arrived through the Cursor or the Claude Code hook).
fn event_id(sid: &str, event: &str, p: &Value) -> String {
    let mut body = p.clone();
    if let Some(o) = body.as_object_mut() {
        o.remove("hook_event_name");
    }
    format!(
        "cu:{sid}:{event}:{:016x}",
        fnv64(body.to_string().as_bytes())
    )
}

fn str_list_first(v: Option<&Value>) -> Option<&str> {
    v?.as_array()?.first()?.as_str()
}

fn parse_hook(p: &Value, now: i64) -> Batch {
    let mut b = Batch::default();
    let Some(sid) = s(p, "conversation_id")
        .or_else(|| s(p, "session_id"))
        .filter(|x| !x.is_empty())
    else {
        return b;
    };
    let event = canonical_event(s(p, "hook_event_name").unwrap_or(""));
    let mut patch = SessionPatch::new(sid, ID);
    patch.ts = Some(now);
    patch.cwd = s(p, "cwd")
        .or_else(|| str_list_first(p.get("workspace_roots")))
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    patch.model = s(p, "model")
        .filter(|m| !m.is_empty() && *m != "default")
        .map(str::to_owned);
    patch.agent_version = s(p, "cursor_version").map(str::to_owned);
    patch.git_branch = s(p, "git_branch").map(str::to_owned);

    let id = event_id(sid, event, p);
    let ev = |kind, summary: String, payload: Value| {
        Event::new(id.clone(), sid, ID, now, kind, summary, payload)
    };

    match event {
        "sessionStart" => {
            let mode = s(p, "composer_mode").unwrap_or("agent");
            let background = p.get("is_background_agent").and_then(Value::as_bool) == Some(true);
            b.events.push(ev(
                EventKind::SessionStart,
                if background {
                    format!("Background agent started ({mode})")
                } else {
                    format!("Session started ({mode})")
                },
                json!({ "mode": mode, "background": background }),
            ));
        }
        "sessionEnd" => {
            let reason = s(p, "reason").unwrap_or("completed");
            let summary = match s(p, "error_message").filter(|e| !e.trim().is_empty()) {
                Some(e) => format!("Session ended with an error: {}", one_line(e, 160)),
                None => format!("Session ended ({})", reason.replace('_', " ")),
            };
            b.events.push(ev(
                EventKind::SessionEnd,
                summary,
                json!({ "reason": reason, "duration_ms": p.get("duration_ms") }),
            ));
        }
        "beforeSubmitPrompt" => {
            let text = s(p, "prompt").unwrap_or("").trim();
            if !text.is_empty() {
                patch.title = Some(one_line(text, 120));
                let files: Vec<&str> = p
                    .get("attachments")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| s(x, "file_path")).collect())
                    .unwrap_or_default();
                b.events.push(ev(
                    EventKind::Prompt,
                    one_line(text, 200),
                    json!({ "text": cap(text), "attachments": files }),
                ));
            }
            patch.status = Some(SessionStatus::Working);
        }
        "afterAgentResponse" => {
            let text = s(p, "text").unwrap_or("");
            if !text.trim().is_empty() {
                b.events.push(ev(
                    EventKind::AssistantMessage,
                    one_line(text, 200),
                    json!({ "text": cap(text), "model": patch.model }),
                ));
            }
        }
        "afterAgentThought" => {
            let text = s(p, "text").unwrap_or("");
            if !text.trim().is_empty() {
                b.events.push(ev(
                    EventKind::Thinking,
                    one_line(text, 200),
                    json!({ "text": cap(text), "duration_ms": p.get("duration_ms") }),
                ));
            }
        }
        "afterShellExecution" => {
            let cmd = s(p, "command").unwrap_or("");
            if !cmd.trim().is_empty() {
                b.events.push(ev(
                    EventKind::CommandExec,
                    one_line(cmd, 200),
                    json!({
                        "tool": "Shell",
                        "command": cmd,
                        "cwd": s(p, "cwd"),
                        "output": cap(s(p, "output").unwrap_or("")),
                        "duration_ms": p.get("duration"),
                        "sandbox": p.get("sandbox"),
                    }),
                ));
            }
        }
        "afterMCPExecution" => {
            let server = s(p, "mcp_server_name").unwrap_or("MCP");
            let tool = s(p, "tool_name").unwrap_or("tool");
            // `tool_input` is a JSON string; keep it structured when it parses.
            let input = match p.get("tool_input") {
                Some(Value::String(raw)) => {
                    serde_json::from_str(raw).unwrap_or_else(|_| json!(cap(raw)))
                }
                Some(v) => v.clone(),
                None => Value::Null,
            };
            b.events.push(ev(
                EventKind::McpCall,
                format!("{server} · {tool}"),
                json!({
                    "tool": tool,
                    "server": server,
                    "input": input,
                    "result": cap(s(p, "result_json").unwrap_or("")),
                    "duration_ms": p.get("duration"),
                }),
            ));
        }
        "afterFileEdit" => {
            let path = s(p, "file_path").unwrap_or("");
            if !path.is_empty() {
                let edits: Vec<Value> = p
                    .get("edits")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|e| {
                                json!({
                                    "old_string": cap(s(e, "old_string").unwrap_or("")),
                                    "new_string": cap(s(e, "new_string").unwrap_or("")),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                b.events.push(ev(
                    EventKind::FileEdit,
                    format!("Edit {path}"),
                    json!({ "tool": "Write", "path": path, "edits": edits }),
                ));
            }
        }
        "postToolUseFailure" => {
            let tool = s(p, "tool_name").unwrap_or("tool");
            let msg = s(p, "error_message").unwrap_or("");
            let kind = s(p, "failure_type").unwrap_or("error");
            let interrupted = p.get("is_interrupt").and_then(Value::as_bool) == Some(true);
            let payload = json!({
                "tool": tool,
                "failure_type": kind,
                "text": cap(msg),
                "tool_use_id": p.get("tool_use_id"),
                "interrupted": interrupted,
            });
            if interrupted || kind == "permission_denied" {
                // The user stopped or refused it: worth a row, not an error alert.
                let what = if interrupted { "interrupted" } else { "denied" };
                b.events
                    .push(ev(EventKind::ToolResult, format!("{tool} {what}"), payload));
            } else {
                b.events.push(ev(
                    EventKind::Error,
                    format!("{tool} failed: {}", one_line(msg, 160)),
                    payload,
                ));
            }
        }
        "subagentStop" => {
            let kind = s(p, "subagent_type").unwrap_or("subagent");
            let status = s(p, "status").unwrap_or("completed");
            let task = s(p, "description").or_else(|| s(p, "task")).unwrap_or("");
            b.events.push(ev(
                EventKind::SubagentStop,
                match status {
                    "completed" => format!("{kind} finished: {}", one_line(task, 140)),
                    other => format!("{kind} {other}: {}", one_line(task, 140)),
                }
                .trim_end_matches([':', ' '])
                .to_owned(),
                json!({
                    "subagent": kind,
                    "status": status,
                    "summary": cap(s(p, "summary").unwrap_or("")),
                    "tool_calls": p.get("tool_call_count"),
                    "duration_ms": p.get("duration_ms"),
                    "modified_files": p.get("modified_files"),
                }),
            ));
        }
        "stop" => {
            let status = s(p, "status").unwrap_or("completed");
            let (kind, summary) = match status {
                "error" => (EventKind::Error, "Turn ended with an error".to_owned()),
                "aborted" => (EventKind::Idle, "Turn aborted".to_owned()),
                _ => (EventKind::Idle, "Finished its turn".to_owned()),
            };
            b.events.push(ev(
                kind,
                summary,
                json!({ "status": status, "loop_count": p.get("loop_count") }),
            ));
            if kind == EventKind::Error {
                // An error also ends the turn: the agent is waiting for the user again.
                patch.status = Some(SessionStatus::Idle);
            }
        }
        _ => {}
    }
    b.sessions.insert(0, patch);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(event: &str) -> Value {
        json!({
            "conversation_id": "c-1", "generation_id": "g-1", "model": "m-1",
            "hook_event_name": event, "cursor_version": "3.13.25",
            "workspace_roots": ["/w/repo"], "user_email": "someone@example.com",
            "transcript_path": null,
        })
    }

    #[test]
    fn replies_never_block() {
        let cont = HookReply::Print(r#"{"continue":true}"#);
        assert_eq!(hook_reply("beforeSubmitPrompt"), cont);
        assert_eq!(hook_reply("UserPromptSubmit"), cont);
        assert_eq!(hook_reply("stop"), HookReply::Print("{}"));
        assert_eq!(hook_reply(""), HookReply::Print("{}"));
        assert_eq!(hook_reply("PreToolUse"), HookReply::FailOpen);
        assert_eq!(hook_reply("beforeShellExecution"), HookReply::FailOpen);
        for e in HOOK_EVENTS {
            assert!(!e.starts_with("before") || *e == "beforeSubmitPrompt");
            assert!(!matches!(*e, "preToolUse" | "subagentStart"));
        }
    }

    #[test]
    fn same_moment_through_claude_hook_is_one_event() {
        let native = base("stop");
        let mut via_claude = native.clone();
        via_claude["hook_event_name"] = json!("Stop");
        let a = parse_hook(&native, 1);
        let b = parse_hook(&via_claude, 2);
        assert_eq!(a.events[0].id, b.events[0].id);
        assert_eq!(a.events[0].kind, EventKind::Idle);
    }

    #[test]
    fn email_is_never_stored() {
        let mut p = base("beforeSubmitPrompt");
        p["prompt"] = json!("Fix it");
        let b = parse_hook(&p, 1);
        let all = serde_json::to_string(&b.events).unwrap()
            + &serde_json::to_string(&b.sessions).unwrap();
        assert!(!all.contains("someone@example.com"));
    }

    #[test]
    fn odd_payloads_never_panic() {
        for p in [
            json!(null),
            json!([]),
            json!({ "conversation_id": 5 }),
            json!({ "conversation_id": "" }),
            json!({ "conversation_id": "c", "hook_event_name": "afterMCPExecution", "tool_input": 3 }),
            json!({ "conversation_id": "c", "hook_event_name": "afterFileEdit", "file_path": "a", "edits": "x" }),
            json!({ "conversation_id": "c", "hook_event_name": "sessionStart", "workspace_roots": "x" }),
        ] {
            let _ = parse_hook(&p, 1);
        }
    }
}
