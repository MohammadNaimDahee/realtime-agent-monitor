//! Codex CLI adapter.
//!
//! Source: rollout files `~/.codex/sessions/YYYY/MM/DD/rollout-<ts>-<session-id>.jsonl`,
//! records `{timestamp, type, payload}`. Content comes from `event_msg/item_completed` items
//! (UserMessage, AgentMessage, Reasoning, CommandExecution, FileChange, McpToolCall, …),
//! which carry structured data such as exit codes and unified diffs. `response_item`s duplicate
//! them and are only used for things items lack (user-input requests).
//!
//! Observed 2026-12-10 (Codex CLI, `gpt-6.x` era). Unknown records are ignored.

use crate::util::{cap, flatten_text, i, one_line, s};
use crate::Adapter;
use fleetperch_core::{fnv64, parse_ts, question, Batch, Event, EventKind, SessionPatch, Usage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ID: &str = "codex";

#[derive(Default)]
pub struct Codex {
    pub root: Option<PathBuf>,
}

impl Adapter for Codex {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Codex CLI"
    }

    fn log_roots(&self) -> Vec<PathBuf> {
        if let Some(r) = &self.root {
            return vec![r.clone()];
        }
        let base = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".codex")));
        base.map(|b| vec![b.join("sessions")]).unwrap_or_default()
    }

    fn is_log_file(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "jsonl")
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("rollout-"))
    }

    fn parse_line(&self, path: &Path, line: &str, ctx: &mut Value) -> Batch {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            return Batch::default();
        };
        parse_record(path, line, &rec, ctx)
    }
}

/// Session id from the file name: `rollout-2026-10-12T23-05-17-<uuid>.jsonl`.
fn sid_from_path(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    (stem.len() >= 36).then(|| stem[stem.len() - 36..].to_owned())
}

fn parse_record(path: &Path, line: &str, rec: &Value, ctx: &mut Value) -> Batch {
    let mut b = Batch::default();
    let ty = s(rec, "type").unwrap_or("");
    let pl = rec.get("payload").cloned().unwrap_or(Value::Null);
    let ts = s(rec, "timestamp").and_then(parse_ts).unwrap_or(0);

    if ty == "session_meta" {
        if let Some(id) = s(&pl, "id").or_else(|| s(&pl, "session_id")) {
            ctx["sid"] = json!(id);
        }
    }
    let Some(sid) = ctx
        .get("sid")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| sid_from_path(path))
    else {
        return b;
    };
    if ts == 0 {
        return b;
    }
    let mut patch = SessionPatch::new(&sid, ID);
    patch.source_path = Some(path.to_string_lossy().into_owned());
    patch.ts = Some(ts);
    let mut patched = false;

    // Stable per-record id: the item id when present, else a hash of the line.
    let rid = |key: &str| -> String { format!("cx:{sid}:{key}") };
    let line_id = || format!("cx:{sid}:{:x}", fnv64(line.as_bytes()));
    let ev = |id: String, kind, summary: String, payload: Value| {
        Event::new(id, sid.as_str(), ID, ts, kind, summary, payload)
    };

    match ty {
        "session_meta" => {
            patch.cwd = s(&pl, "cwd").map(str::to_owned);
            patch.agent_version = s(&pl, "cli_version").map(str::to_owned);
            patch.git_branch = pl
                .get("git")
                .and_then(|g| s(g, "branch"))
                .map(str::to_owned);
            patched = true;
            b.events.push(ev(
                rid("start"),
                EventKind::SessionStart,
                format!(
                    "Session started ({})",
                    s(&pl, "source")
                        .or_else(|| s(&pl, "originator"))
                        .unwrap_or("cli")
                ),
                json!({ "source": pl.get("source"), "originator": pl.get("originator") }),
            ));
        }
        "turn_context" => {
            patch.model = s(&pl, "model").map(str::to_owned);
            patch.cwd = s(&pl, "cwd").map(str::to_owned);
            if let Some(m) = &patch.model {
                ctx["model"] = json!(m);
            }
            patched = true;
        }
        "event_msg" => match s(&pl, "type").unwrap_or("") {
            "item_completed" => {
                if let Some(item) = pl.get("item") {
                    if let Some(e) = item_event(item, &sid, ts, ctx, &mut patch) {
                        b.events.push(e);
                    }
                }
            }
            "task_complete" => {
                let ms = i(&pl, "duration_ms");
                let last = s(&pl, "last_agent_message").unwrap_or("");
                b.events.push(ev(
                    rid(&format!("done:{}", s(&pl, "turn_id").unwrap_or(""))),
                    EventKind::Idle,
                    if last.is_empty() {
                        format!("Turn finished in {}s", ms / 1000)
                    } else {
                        one_line(last, 200)
                    },
                    json!({ "duration_ms": ms }),
                ));
            }
            "turn_aborted" => b.events.push(ev(
                rid(&format!("abort:{}", s(&pl, "turn_id").unwrap_or(""))),
                EventKind::Idle,
                format!(
                    "Turn aborted ({})",
                    s(&pl, "reason").unwrap_or("interrupted")
                ),
                json!({ "reason": pl.get("reason") }),
            )),
            "token_count" => {
                if let Some(u) = pl.get("info").and_then(|x| x.get("last_token_usage")) {
                    let cached = i(u, "cached_input_tokens");
                    let usage = Usage {
                        // Codex reports input including cached tokens; split them.
                        input: (i(u, "input_tokens") - cached).max(0),
                        output: i(u, "output_tokens"),
                        cache_read: cached,
                        cache_write: i(u, "cache_write_input_tokens"),
                        context: i(u, "input_tokens"),
                    };
                    let mut p = serde_json::to_value(usage).unwrap_or(Value::Null);
                    p["model"] = ctx.get("model").cloned().unwrap_or(Value::Null);
                    b.events
                        .push(ev(line_id(), EventKind::Usage, String::new(), p));
                }
            }
            "error" | "stream_error" => {
                let msg = s(&pl, "message").unwrap_or("Codex error");
                b.events.push(ev(
                    line_id(),
                    EventKind::Error,
                    one_line(msg, 200),
                    json!({ "text": msg }),
                ));
            }
            t if t.contains("approval") => {
                let what = s(&pl, "command")
                    .map(str::to_owned)
                    .or_else(|| pl.get("command").map(flatten_text))
                    .unwrap_or_else(|| t.replace('_', " "));
                b.events.push(ev(
                    line_id(),
                    EventKind::PermissionRequest,
                    format!("Needs approval: {}", one_line(&what, 160)),
                    pl.clone(),
                ));
            }
            _ => {}
        },
        // The blocking question tool. Codex waits until it gets a `function_call_output`.
        "response_item"
            if s(&pl, "type") == Some("function_call")
                && s(&pl, "name") == Some("request_user_input") =>
        {
            let args = s(&pl, "arguments")
                .and_then(|a| serde_json::from_str::<Value>(a).ok())
                .unwrap_or(Value::Null);
            let questions =
                question::normalize(args.get("questions").unwrap_or(&Value::Null), "question");
            let summary = if questions.is_empty() {
                "Asking you a question".to_owned()
            } else {
                format!("Asks: {}", one_line(&question::digest(&questions), 190))
            };
            let call_id = s(&pl, "call_id").unwrap_or("");
            ctx["ask"] = json!(call_id);
            b.events.push(ev(
                rid(&format!("ask:{call_id}")),
                EventKind::PermissionRequest,
                summary,
                json!({ "questions": questions, "blocking": true, "answer_in": "terminal" }),
            ));
        }
        // The answer to that question: clears the inbox item right away.
        "response_item"
            if s(&pl, "type") == Some("function_call_output")
                && s(&pl, "call_id").is_some()
                && s(&pl, "call_id") == ctx.get("ask").and_then(Value::as_str) =>
        {
            let call_id = s(&pl, "call_id").unwrap_or("").to_owned();
            if let Some(o) = ctx.as_object_mut() {
                o.remove("ask");
            }
            let mut e = ev(
                rid(&format!("ask-out:{call_id}")),
                EventKind::ToolResult,
                "Question answered".into(),
                json!({ "tool": "request_user_input" }),
            );
            e.parent_id = Some(rid(&format!("ask:{call_id}")));
            b.events.push(e);
        }
        _ => {}
    }

    if patched || patch.title.is_some() || patch.git_branch.is_some() || !b.events.is_empty() {
        b.sessions.push(patch);
    }
    b
}

fn item_event(
    item: &Value,
    sid: &str,
    ts: i64,
    ctx: &mut Value,
    patch: &mut SessionPatch,
) -> Option<Event> {
    let id = format!("cx:{sid}:item:{}", s(item, "id")?);
    let ev = |kind, summary: String, payload: Value| {
        Event::new(id.clone(), sid, ID, ts, kind, summary, payload)
    };
    match s(item, "type")? {
        "UserMessage" => {
            let text = flatten_text(item.get("content")?);
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            if ctx.get("titled").is_none() {
                patch.title = Some(one_line(text, 120));
                ctx["titled"] = json!(true);
            }
            Some(ev(
                EventKind::Prompt,
                one_line(text, 200),
                json!({ "text": cap(text) }),
            ))
        }
        "AgentMessage" => {
            let text = flatten_text(item.get("content").unwrap_or(&Value::Null));
            // `request_user_input_async`: questions posted while Codex keeps working.
            let questions =
                question::normalize(item.get("questions").unwrap_or(&Value::Null), "title");
            if text.trim().is_empty() && questions.is_empty() {
                return None;
            }
            let mut payload = json!({ "text": cap(&text), "phase": item.get("phase") });
            let summary = if questions.is_empty() {
                one_line(&text, 200)
            } else {
                let d = question::digest(&questions);
                payload["questions"] = json!(questions);
                payload["blocking"] = json!(false);
                format!("Asks: {}", one_line(&d, 190))
            };
            Some(ev(EventKind::AssistantMessage, summary, payload))
        }
        "Reasoning" => {
            let text = flatten_text(item.get("summary_text").unwrap_or(&Value::Null));
            // Reasoning is usually encrypted; only the summary (if any) is readable.
            (!text.trim().is_empty()).then(|| {
                ev(
                    EventKind::Thinking,
                    one_line(&text, 200),
                    json!({ "text": cap(&text) }),
                )
            })
        }
        "CommandExecution" => {
            let cmd = match item.get("command") {
                Some(Value::Array(parts)) => shell_display(parts),
                Some(Value::String(c)) => c.clone(),
                _ => String::new(),
            };
            let exit = item.get("exit_code").and_then(Value::as_i64);
            let output = s(item, "aggregated_output").unwrap_or("");
            let mut e = ev(
                EventKind::CommandExec,
                one_line(&cmd, 200),
                json!({
                    "command": cmd,
                    "cwd": item.get("cwd"),
                    "exit_code": exit,
                    "status": item.get("status"),
                    "output": cap(output),
                    "duration": item.get("duration"),
                }),
            );
            if exit.is_some_and(|c| c != 0) {
                e.summary = format!("{} (exit {})", e.summary, exit.unwrap_or_default());
            }
            Some(e)
        }
        "FileChange" => {
            let changes = item.get("changes")?.as_object()?;
            let files: Vec<Value> = changes
                .iter()
                .map(|(path, c)| {
                    json!({
                        "path": path,
                        "change": c.get("type"),
                        "diff": c.get("unified_diff").and_then(Value::as_str).map(cap),
                        "content": c.get("content").and_then(Value::as_str).map(cap),
                        "move_path": c.get("move_path"),
                    })
                })
                .collect();
            let first = changes.keys().next().map(String::as_str).unwrap_or("");
            let summary = if files.len() == 1 {
                format!("Edit {first}")
            } else {
                format!("Edit {} files ({first}, …)", files.len())
            };
            Some(ev(
                EventKind::FileEdit,
                summary,
                json!({ "path": first, "files": files, "status": item.get("status") }),
            ))
        }
        "McpToolCall" => {
            let server = s(item, "server").unwrap_or("");
            let tool = s(item, "tool").unwrap_or("");
            Some(ev(
                EventKind::McpCall,
                format!("{server} · {tool}"),
                json!({ "server": server, "tool": tool, "input": item.get("arguments"), "status": item.get("status") }),
            ))
        }
        "ImageView" => Some(ev(
            EventKind::ToolCall,
            format!("View image {}", s(item, "path").unwrap_or("")),
            json!({ "tool": "view_image", "input": { "path": item.get("path") } }),
        )),
        "Extension" => Some(ev(
            EventKind::ToolCall,
            format!(
                "{} {}",
                s(item, "kind").unwrap_or("extension"),
                one_line(s(item, "query").unwrap_or(""), 160)
            ),
            json!({ "tool": item.get("kind"), "input": { "query": item.get("query") } }),
        )),
        "ContextCompaction" => Some(ev(
            EventKind::AssistantMessage,
            "Conversation compacted".into(),
            json!({ "text": "Context was compacted.", "system": true }),
        )),
        _ => None,
    }
}

/// Render an argv as a shell-ish string; unwrap `bash -lc "<script>"`.
fn shell_display(parts: &[Value]) -> String {
    let argv: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
    if argv.len() >= 3
        && matches!(argv[0].rsplit('/').next(), Some("bash" | "zsh" | "sh"))
        && argv[1].starts_with('-')
        && argv[1].contains('c')
    {
        return argv[2..].join(" ");
    }
    argv.iter()
        .map(|a| {
            if a.contains(char::is_whitespace) {
                format!("'{a}'")
            } else {
                (*a).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
