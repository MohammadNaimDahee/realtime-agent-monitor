//! Claude Code adapter.
//!
//! Sources:
//! - transcripts: `~/.claude/projects/<cwd-slug>/<session-id>.jsonl` (full content, near real-time)
//! - hooks: `fleetperch hook claude-code` (attention signals: Notification, Stop, SessionStart/End, …)
//!
//! Record shapes observed 2026-12-10 (Claude Code 2.x). Formats drift: unknown records are ignored.

use crate::util::{cap, flatten_text, i, one_line, s, strip_injected};
use crate::Adapter;
use fleetperch_core::{parse_ts, Batch, Event, EventKind, SessionPatch, SessionStatus, Usage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ID: &str = "claude-code";

#[derive(Default)]
pub struct ClaudeCode {
    /// Override for tests.
    pub root: Option<PathBuf>,
}

impl Adapter for ClaudeCode {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Claude Code"
    }

    fn log_roots(&self) -> Vec<PathBuf> {
        if let Some(r) = &self.root {
            return vec![r.clone()];
        }
        let base = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".claude")));
        base.map(|b| vec![b.join("projects")]).unwrap_or_default()
    }

    fn is_log_file(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "jsonl")
    }

    fn parse_line(&self, path: &Path, line: &str, ctx: &mut Value) -> Batch {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            return Batch::default();
        };
        parse_record(path, &rec, ctx)
    }

    fn handle_hook(&self, payload: &Value, now: i64) -> Batch {
        parse_hook(payload, now)
    }
}

fn parse_record(path: &Path, rec: &Value, ctx: &mut Value) -> Batch {
    let mut b = Batch::default();
    let Some(sid) = s(rec, "sessionId").or_else(|| s(rec, "session_id")) else {
        return b;
    };
    let ty = s(rec, "type").unwrap_or("");
    if ty == "ai-title" {
        // Claude Code's own generated session title: better than the first prompt.
        if let Some(t) = s(rec, "aiTitle").filter(|t| !t.trim().is_empty()) {
            let mut p = SessionPatch::new(sid, ID);
            p.title = Some(one_line(t, 120));
            p.replace_title = true;
            b.sessions.push(p);
        }
        return b;
    }
    if !matches!(ty, "user" | "assistant" | "system") {
        return b;
    }
    let uuid = s(rec, "uuid").unwrap_or("");
    let ts = s(rec, "timestamp").and_then(parse_ts).unwrap_or(0);
    if uuid.is_empty() || ts == 0 {
        return b;
    }
    let sidechain = rec
        .get("isSidechain")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_meta = rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false);

    // Session metadata.
    let mut patch = SessionPatch::new(sid, ID);
    patch.cwd = s(rec, "cwd").map(str::to_owned);
    patch.git_branch = s(rec, "gitBranch")
        .filter(|b| !b.is_empty())
        .map(str::to_owned);
    patch.agent_version = s(rec, "version").map(str::to_owned);
    patch.source_path = Some(path.to_string_lossy().into_owned());
    patch.ts = Some(ts);
    let msg = rec.get("message").cloned().unwrap_or(Value::Null);
    if ty == "assistant" {
        patch.model = s(&msg, "model")
            .filter(|m| !m.starts_with('<'))
            .map(str::to_owned);
    }

    let base = |idx: usize| format!("cc:{uuid}:{idx}");
    let mk = |id: String, kind, summary: String, payload: Value| {
        let mut payload = payload;
        if sidechain {
            payload["sidechain"] = json!(true);
        }
        Event::new(id, sid, ID, ts, kind, summary, payload)
    };

    match ty {
        "user" if !is_meta => {
            let content = msg.get("content").cloned().unwrap_or(Value::Null);
            match &content {
                Value::String(text) => {
                    if let Some(ev) = prompt_event(text, base(0), &mk) {
                        if !sidechain && ctx.get("titled").is_none() {
                            patch.title = Some(one_line(&ev.summary, 120));
                            ctx["titled"] = json!(true);
                        }
                        b.events.push(ev);
                    }
                }
                Value::Array(blocks) => {
                    for (idx, blk) in blocks.iter().enumerate() {
                        match s(blk, "type") {
                            Some("text") => {
                                if let Some(ev) =
                                    prompt_event(s(blk, "text").unwrap_or(""), base(idx), &mk)
                                {
                                    if !sidechain && ctx.get("titled").is_none() {
                                        patch.title = Some(one_line(&ev.summary, 120));
                                        ctx["titled"] = json!(true);
                                    }
                                    b.events.push(ev);
                                }
                            }
                            Some("tool_result") => {
                                let tool_id = s(blk, "tool_use_id").unwrap_or("");
                                let out = flatten_text(blk.get("content").unwrap_or(&Value::Null));
                                let is_error = blk
                                    .get("is_error")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                let summary = if is_error {
                                    format!("Error: {}", one_line(&out, 160))
                                } else {
                                    one_line(&out, 160)
                                };
                                b.events.push(
                                    mk(
                                        format!("cc:result:{tool_id}"),
                                        EventKind::ToolResult,
                                        summary,
                                        json!({ "output": cap(&out), "is_error": is_error, "tool_use_id": tool_id }),
                                    )
                                    .with_parent(format!("cc:tool:{tool_id}")),
                                );
                            }
                            Some("image") => b.events.push(mk(
                                base(idx),
                                EventKind::Prompt,
                                "[image]".into(),
                                json!({ "text": "[image]" }),
                            )),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        "assistant" => {
            if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
                for (idx, blk) in blocks.iter().enumerate() {
                    match s(blk, "type") {
                        Some("text") => {
                            let text = s(blk, "text").unwrap_or("");
                            if !text.trim().is_empty() {
                                b.events.push(mk(
                                    base(idx),
                                    EventKind::AssistantMessage,
                                    one_line(text, 200),
                                    json!({ "text": cap(text) }),
                                ));
                            }
                        }
                        Some("thinking") => {
                            let text = s(blk, "thinking").unwrap_or("");
                            // Empty thinking = redacted/summarized by the API; nothing to show.
                            if !text.trim().is_empty() {
                                b.events.push(mk(
                                    base(idx),
                                    EventKind::Thinking,
                                    one_line(text, 200),
                                    json!({ "text": cap(text) }),
                                ));
                            }
                        }
                        Some("tool_use") => b.events.push(tool_use_event(blk, ts, &mk)),
                        _ => {}
                    }
                }
            }
            // Usage: one assistant message spans several lines with the same message.id; count once.
            if let (Some(mid), Some(u)) = (s(&msg, "id"), msg.get("usage")) {
                if ctx.get("last_msg").and_then(Value::as_str) != Some(mid) {
                    ctx["last_msg"] = json!(mid);
                    let usage = Usage {
                        input: i(u, "input_tokens"),
                        output: i(u, "output_tokens"),
                        cache_read: i(u, "cache_read_input_tokens"),
                        cache_write: i(u, "cache_creation_input_tokens"),
                        context: if sidechain {
                            0
                        } else {
                            i(u, "input_tokens")
                                + i(u, "cache_read_input_tokens")
                                + i(u, "cache_creation_input_tokens")
                        },
                    };
                    let mut p = serde_json::to_value(usage).unwrap_or(Value::Null);
                    p["model"] = msg.get("model").cloned().unwrap_or(Value::Null);
                    b.events.push(Event::new(
                        format!("cc:usage:{mid}"),
                        sid,
                        ID,
                        ts,
                        EventKind::Usage,
                        "",
                        p,
                    ));
                }
            }
        }
        "system" => match s(rec, "subtype") {
            Some("turn_duration") if !sidechain => {
                let ms = i(rec, "durationMs");
                b.events.push(mk(
                    base(0),
                    EventKind::Idle,
                    format!("Turn finished in {}", human_duration(ms)),
                    json!({ "duration_ms": ms }),
                ));
            }
            Some("api_error") => {
                let text = flatten_text(rec.get("content").unwrap_or(&Value::Null));
                b.events.push(mk(
                    base(0),
                    EventKind::Error,
                    one_line(&text, 200),
                    json!({ "text": text }),
                ));
            }
            Some("compact_boundary") => b.events.push(mk(
                base(0),
                EventKind::AssistantMessage,
                "Conversation compacted".into(),
                json!({ "text": "Context was compacted.", "system": true }),
            )),
            _ => {}
        },
        _ => {}
    }

    if !b.events.is_empty() || patch.model.is_some() {
        b.sessions.push(patch);
    }
    b
}

fn prompt_event(
    raw: &str,
    id: String,
    mk: &impl Fn(String, EventKind, String, Value) -> Event,
) -> Option<Event> {
    // Slash commands are recorded as <command-name>/x</command-name><command-args>…
    if let Some(start) = raw.find("<command-name>") {
        let rest = &raw[start + "<command-name>".len()..];
        let name = rest.split("</command-name>").next().unwrap_or("").trim();
        let args = raw
            .split("<command-args>")
            .nth(1)
            .and_then(|r| r.split("</command-args>").next())
            .unwrap_or("")
            .trim();
        let text = if args.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {args}")
        };
        return Some(mk(
            id,
            EventKind::Prompt,
            one_line(&text, 200),
            json!({ "text": text, "command": name }),
        ));
    }
    let text = strip_injected(raw);
    if text.is_empty() || text.starts_with("<local-command") || text.starts_with("Caveat:") {
        return None;
    }
    Some(mk(
        id,
        EventKind::Prompt,
        one_line(&text, 200),
        json!({ "text": cap(&text) }),
    ))
}

fn tool_use_event(
    blk: &Value,
    _ts: i64,
    mk: &impl Fn(String, EventKind, String, Value) -> Event,
) -> Event {
    let tool_id = s(blk, "id").unwrap_or("");
    let name = s(blk, "name").unwrap_or("tool");
    let input = blk.get("input").cloned().unwrap_or(Value::Null);
    let id = format!("cc:tool:{tool_id}");
    let path = s(&input, "file_path")
        .or_else(|| s(&input, "notebook_path"))
        .unwrap_or("");
    match name {
        "Bash" | "BashOutput" | "PowerShell" => {
            let cmd = s(&input, "command").unwrap_or("");
            mk(
                id,
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({ "tool": name, "command": cmd, "description": input.get("description"), "background": input.get("run_in_background") }),
            )
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let edits = if name == "MultiEdit" {
                input.get("edits").cloned().unwrap_or(json!([]))
            } else if name == "Write" {
                json!([{ "old_string": "", "new_string": cap(s(&input, "content").unwrap_or("")) }])
            } else {
                json!([{ "old_string": cap(s(&input, "old_string").unwrap_or("")), "new_string": cap(s(&input, "new_string").or_else(|| s(&input, "new_source")).unwrap_or("")) }])
            };
            mk(
                id,
                EventKind::FileEdit,
                format!("{name} {path}"),
                json!({ "tool": name, "path": path, "edits": edits, "create": name == "Write" }),
            )
        }
        "Task" | "Agent" => {
            let desc = s(&input, "description").unwrap_or("");
            let kind = s(&input, "subagent_type").unwrap_or("agent");
            mk(
                id,
                EventKind::SubagentStart,
                format!("{kind}: {}", one_line(desc, 160)),
                json!({ "tool": name, "input": input }),
            )
        }
        n if n.starts_with("mcp__") => {
            let mut parts = n.splitn(3, "__").skip(1);
            let server = parts.next().unwrap_or("");
            let tool = parts.next().unwrap_or("");
            mk(
                id,
                EventKind::McpCall,
                format!("{server} · {tool}"),
                json!({ "tool": n, "server": server, "input": input }),
            )
        }
        _ => {
            let hint = s(&input, "file_path")
                .or_else(|| s(&input, "pattern"))
                .or_else(|| s(&input, "url"))
                .or_else(|| s(&input, "query"))
                .or_else(|| s(&input, "path"))
                .or_else(|| s(&input, "skill"))
                .unwrap_or("");
            let summary = if hint.is_empty() {
                name.to_owned()
            } else {
                format!("{name} {}", one_line(hint, 160))
            };
            mk(
                id,
                EventKind::ToolCall,
                summary,
                json!({ "tool": name, "input": input }),
            )
        }
    }
}

/// Hooks give the real-time attention signals the transcript lacks (approval waits).
fn parse_hook(p: &Value, now: i64) -> Batch {
    let mut b = Batch::default();
    let Some(sid) = s(p, "session_id") else {
        return b;
    };
    let event = s(p, "hook_event_name").unwrap_or("");
    let mut patch = SessionPatch::new(sid, ID);
    patch.cwd = s(p, "cwd").map(str::to_owned);
    patch.source_path = s(p, "transcript_path").map(str::to_owned);
    patch.ts = Some(now);
    let hook_id = |suffix: &str| format!("cc:hook:{sid}:{event}:{now}:{suffix}");

    match event {
        "Notification" => {
            let message = s(p, "message").unwrap_or("Claude needs your attention");
            let lower = message.to_lowercase();
            if lower.contains("permission") || lower.contains("approve") || lower.contains("allow")
            {
                b.events.push(Event::new(
                    hook_id("perm"),
                    sid,
                    ID,
                    now,
                    EventKind::PermissionRequest,
                    message,
                    json!({ "message": message }),
                ));
            } else if lower.contains("waiting for your input") || lower.contains("idle") {
                patch.status = Some(SessionStatus::Idle);
            } else {
                b.events.push(Event::new(
                    hook_id("note"),
                    sid,
                    ID,
                    now,
                    EventKind::PermissionRequest,
                    message,
                    json!({ "message": message }),
                ));
            }
        }
        "PermissionRequest" => {
            let tool = s(p, "tool_name").unwrap_or("a tool");
            let input = p.get("tool_input").cloned().unwrap_or(Value::Null);
            let detail = s(&input, "command")
                .or_else(|| s(&input, "file_path"))
                .unwrap_or("");
            b.events.push(Event::new(
                hook_id("perm"),
                sid,
                ID,
                now,
                EventKind::PermissionRequest,
                format!("Wants to use {tool} {}", one_line(detail, 160))
                    .trim()
                    .to_owned(),
                json!({ "tool": tool, "input": input }),
            ));
        }
        "UserPromptSubmit" | "PreToolUse" | "PostToolUse" => {
            patch.status = Some(SessionStatus::Working)
        }
        "Stop" => patch.status = Some(SessionStatus::Idle),
        "SessionStart" => b.events.push(Event::new(
            hook_id("start"),
            sid,
            ID,
            now,
            EventKind::SessionStart,
            format!("Session started ({})", s(p, "source").unwrap_or("startup")),
            json!({ "source": p.get("source") }),
        )),
        "SessionEnd" => b.events.push(Event::new(
            hook_id("end"),
            sid,
            ID,
            now,
            EventKind::SessionEnd,
            format!("Session ended ({})", s(p, "reason").unwrap_or("exit")),
            json!({ "reason": p.get("reason") }),
        )),
        "SubagentStop" => b.events.push(Event::new(
            hook_id("sub"),
            sid,
            ID,
            now,
            EventKind::SubagentStop,
            "Subagent finished",
            json!({}),
        )),
        _ => {}
    }
    b.sessions.push(patch);
    b
}

fn human_duration(ms: i64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}
