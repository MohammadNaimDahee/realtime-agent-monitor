//! GitHub Copilot CLI adapter.
//!
//! Source: `$COPILOT_HOME/session-state/<session-id>/events.jsonl` (default `~/.copilot`), one
//! session event per line: `{type, data, id, timestamp, parentId, agentId?, ephemeral?}`. The
//! event catalogue is `schemas/session-events.schema.json` in the `@github/copilot` package.
//! Copilot writes only non-ephemeral events, so streaming deltas, `assistant.usage`,
//! `session.idle` and `user_input.requested` are normally absent; the `agentStop` hook supplies
//! "finished its turn" in real time instead.
//!
//! Hooks (`fleetperch hook copilot --event <name>`) use Copilot's camelCase payloads:
//! `{sessionId, timestamp (epoch ms), cwd, …}`. The payload does not name its event, so the hook
//! command passes it and `fleetperch hook` adds it as `hook_event_name` (only `notification`
//! payloads carry that field themselves, as `"Notification"`).
//!
//! Verified against `@github/copilot` 1.0.60 sources and the 1.0.125 hook reference
//! (2026-12-11). Unknown records and fields are ignored.

use crate::util::{cap, i, one_line, s};
use crate::Adapter;
use fleetperch_core::{
    parse_ts, question, Batch, Event, EventKind, SessionPatch, SessionStatus, Usage,
};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const ID: &str = "copilot";

/// The file each session directory holds its event log in.
const EVENTS_FILE: &str = "events.jsonl";

/// Tools that only update Copilot's own status line; not worth a timeline row.
const QUIET_TOOLS: &[&str] = &["report_intent"];

#[derive(Default)]
pub struct Copilot {
    /// Overrides `$COPILOT_HOME/session-state` (tests).
    pub root: Option<PathBuf>,
}

/// `$COPILOT_HOME`, else `~/.copilot`.
pub fn copilot_home() -> Option<PathBuf> {
    std::env::var_os("COPILOT_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".copilot")))
}

impl Adapter for Copilot {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "GitHub Copilot CLI"
    }

    fn log_roots(&self) -> Vec<PathBuf> {
        if let Some(r) = &self.root {
            return vec![r.clone()];
        }
        copilot_home()
            .map(|h| vec![h.join("session-state")])
            .unwrap_or_default()
    }

    /// Only `<root>/<session-id>/events.jsonl`; other files in a session directory
    /// (checkpoints, plans, workspace metadata) are not event logs.
    fn is_log_file(&self, path: &Path) -> bool {
        path.file_name().is_some_and(|n| n == EVENTS_FILE)
            && path
                .parent()
                .and_then(Path::parent)
                .is_some_and(|grand| self.log_roots().iter().any(|r| r == grand))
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

/// Session id from the directory name: `session-state/<id>/events.jsonl`.
fn sid_from_path(path: &Path) -> Option<String> {
    let name = path.parent()?.file_name()?.to_str()?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn parse_record(path: &Path, rec: &Value, ctx: &mut Value) -> Batch {
    let mut b = Batch::default();
    if !ctx.is_object() {
        *ctx = json!({});
    }
    let ty = s(rec, "type").unwrap_or("");
    let data = rec.get("data").unwrap_or(&Value::Null);
    let ts = s(rec, "timestamp").and_then(parse_ts).unwrap_or(0);
    let Some(rid) = s(rec, "id").filter(|r| !r.is_empty()) else {
        return b;
    };
    if ty == "session.start" {
        if let Some(id) = s(data, "sessionId") {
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
    // Events a subagent produced carry its id; tag them so they read as side work.
    let subagent = s(rec, "agentId").filter(|a| !a.is_empty());

    let mut patch = SessionPatch::new(&sid, ID);
    patch.source_path = Some(path.to_string_lossy().into_owned());
    patch.ts = Some(ts);
    let mut patched = false;

    let id = |suffix: &str| format!("cp:{sid}:{rid}{suffix}");
    let ev = |id: String, kind, summary: String, mut payload: Value| {
        if let (Some(a), Some(o)) = (subagent, payload.as_object_mut()) {
            o.insert("sidechain".into(), json!(true));
            o.insert("agent_id".into(), json!(a));
        }
        Event::new(id, sid.as_str(), ID, ts, kind, summary, payload)
    };

    match ty {
        "session.start" | "session.resume" => {
            apply_context(data.get("context").unwrap_or(&Value::Null), &mut patch);
            patch.model = s(data, "selectedModel").map(str::to_owned);
            patch.agent_version = s(data, "copilotVersion").map(str::to_owned);
            if let Some(m) = &patch.model {
                ctx["model"] = json!(m);
            }
            patched = true;
            let resumed = ty == "session.resume";
            b.events.push(ev(
                id(""),
                EventKind::SessionStart,
                if resumed {
                    "Session resumed".to_owned()
                } else {
                    format!(
                        "Session started ({})",
                        s(data, "producer").unwrap_or("copilot")
                    )
                },
                json!({ "resumed": resumed, "producer": data.get("producer") }),
            ));
        }
        "session.context_changed" => {
            apply_context(data, &mut patch);
            patched = true;
        }
        "session.model_change" => {
            if let Some(m) = s(data, "newModel") {
                patch.model = Some(m.to_owned());
                ctx["model"] = json!(m);
                patched = true;
            }
        }
        "session.title_changed" => {
            if let Some(t) = s(data, "title").filter(|t| !t.trim().is_empty()) {
                patch.title = Some(one_line(t, 120));
                patch.replace_title = true;
                patched = true;
            }
        }
        "user.message" => {
            let text = s(data, "content").unwrap_or("").trim();
            if !text.is_empty() {
                if subagent.is_none() && ctx.get("titled").is_none() {
                    patch.title = Some(one_line(text, 120));
                    ctx["titled"] = json!(true);
                }
                b.events.push(ev(
                    id(""),
                    EventKind::Prompt,
                    one_line(text, 200),
                    json!({ "text": cap(text), "mode": data.get("agentMode"), "source": data.get("source") }),
                ));
            }
        }
        "assistant.message" => {
            let model = s(data, "model")
                .map(str::to_owned)
                .or_else(|| ctx.get("model").and_then(Value::as_str).map(str::to_owned));
            if let Some(r) = s(data, "reasoningText").filter(|r| !r.trim().is_empty()) {
                b.events.push(ev(
                    id(":think"),
                    EventKind::Thinking,
                    one_line(r, 200),
                    json!({ "text": cap(r) }),
                ));
            }
            let text = s(data, "content").unwrap_or("");
            if !text.trim().is_empty() {
                b.events.push(ev(
                    id(""),
                    EventKind::AssistantMessage,
                    one_line(text, 200),
                    json!({ "text": cap(text), "model": model }),
                ));
            }
            // Output tokens are recorded per message; input and cache totals only arrive with
            // `session.shutdown` (see there), which subtracts what was counted here.
            let out = i(data, "outputTokens");
            if out > 0 {
                let run = ctx.get("run_out").and_then(Value::as_i64).unwrap_or(0);
                ctx["run_out"] = json!(run.saturating_add(out));
                let usage = Usage {
                    output: out,
                    ..Usage::default()
                };
                let mut p = serde_json::to_value(usage).unwrap_or(Value::Null);
                p["model"] = json!(model);
                b.events
                    .push(ev(id(":usage"), EventKind::Usage, String::new(), p));
            }
        }
        "tool.execution_start" => {
            let call = s(data, "toolCallId").unwrap_or(rid);
            let name = s(data, "toolName").unwrap_or("tool");
            if QUIET_TOOLS.contains(&name) {
                remember_quiet(ctx, call);
            } else {
                let args = data.get("arguments").cloned().unwrap_or(Value::Null);
                if name == "ask_user" {
                    ctx["ask"] = json!(call);
                }
                let tool_id = format!("cp:{sid}:tool:{call}");
                b.events
                    .push(tool_event(tool_id, name, call, &args, data, &ev));
            }
        }
        "tool.execution_complete" => {
            let call = s(data, "toolCallId").unwrap_or("");
            if !call.is_empty() && !forget_quiet(ctx, call) {
                let ok = data.get("success").and_then(Value::as_bool).unwrap_or(true);
                let result = data.get("result").unwrap_or(&Value::Null);
                let out = s(result, "content")
                    .or_else(|| data.get("error").and_then(|e| s(e, "message")))
                    .unwrap_or("");
                let exit = exit_code(result).or_else(|| exit_from_text(out));
                let answered = ctx.get("ask").and_then(Value::as_str) == Some(call);
                if answered {
                    if let Some(o) = ctx.as_object_mut() {
                        o.remove("ask");
                    }
                }
                let summary = if answered {
                    "Question answered".to_owned()
                } else if ok {
                    one_line(out, 160)
                } else {
                    format!("Error: {}", one_line(out, 160))
                };
                b.events.push(
                    ev(
                        format!("cp:{sid}:result:{call}"),
                        EventKind::ToolResult,
                        summary,
                        json!({ "output": cap(out), "is_error": !ok, "exit_code": exit, "tool_use_id": call }),
                    )
                    .with_parent(format!("cp:{sid}:tool:{call}")),
                );
            }
        }
        "subagent.completed" | "subagent.failed" => {
            let call = s(data, "toolCallId").unwrap_or("");
            let name = s(data, "agentDisplayName")
                .or_else(|| s(data, "agentName"))
                .unwrap_or("subagent");
            let failed = ty == "subagent.failed";
            let mut e = ev(
                id(""),
                EventKind::SubagentStop,
                if failed {
                    format!(
                        "{name} failed: {}",
                        one_line(s(data, "error").unwrap_or(""), 160)
                    )
                } else {
                    format!("{name} finished")
                },
                json!({
                    "subagent": s(data, "agentName"),
                    "tool_calls": data.get("totalToolCalls"),
                    "tokens": data.get("totalTokens"),
                    "duration_ms": data.get("durationMs"),
                    "error": data.get("error"),
                }),
            );
            if !call.is_empty() {
                e.parent_id = Some(format!("cp:{sid}:tool:{call}"));
            }
            b.events.push(e);
        }
        "permission.requested"
            if data.get("resolvedByHook").and_then(Value::as_bool) != Some(true) =>
        {
            let req = data
                .get("permissionRequest")
                .or_else(|| data.get("promptRequest"))
                .unwrap_or(&Value::Null);
            let request_id = s(data, "requestId").unwrap_or(rid);
            b.events.push(ev(
                format!("cp:{sid}:perm:{request_id}"),
                EventKind::PermissionRequest,
                permission_summary(req),
                permission_payload(req),
            ));
        }
        "permission.completed" => {
            let request_id = s(data, "requestId").unwrap_or("");
            let kind = data
                .get("result")
                .and_then(|r| s(r, "kind"))
                .unwrap_or("completed");
            if !request_id.is_empty() {
                b.events.push(
                    ev(
                        id(""),
                        EventKind::ToolResult,
                        format!("Permission {}", kind.replace('-', " ")),
                        json!({ "permission": kind }),
                    )
                    .with_parent(format!("cp:{sid}:perm:{request_id}")),
                );
            }
        }
        "session.task_complete" => {
            let summary = s(data, "summary").unwrap_or("");
            b.events.push(ev(
                id(""),
                EventKind::Idle,
                if summary.trim().is_empty() {
                    "Task complete".to_owned()
                } else {
                    one_line(summary, 200)
                },
                json!({ "success": data.get("success") }),
            ));
        }
        // Ephemeral: present only if a Copilot version starts persisting it.
        "session.idle" => b.events.push(ev(
            id(""),
            EventKind::Idle,
            "Finished its turn".to_owned(),
            json!({ "aborted": data.get("aborted") }),
        )),
        "abort" => b.events.push(ev(
            id(""),
            EventKind::Idle,
            format!(
                "Turn aborted ({})",
                s(data, "reason").unwrap_or("interrupted").replace('_', " ")
            ),
            json!({ "reason": data.get("reason") }),
        )),
        "session.error" => {
            let msg = s(data, "message").unwrap_or("Copilot error");
            b.events.push(ev(
                id(""),
                EventKind::Error,
                one_line(msg, 200),
                json!({ "text": cap(msg), "error_type": data.get("errorType"), "status": data.get("statusCode") }),
            ));
        }
        "session.compaction_complete"
            if data.get("success").and_then(Value::as_bool) != Some(false) =>
        {
            b.events.push(ev(
                id(""),
                EventKind::AssistantMessage,
                "Conversation compacted".into(),
                json!({ "text": "Context was compacted.", "system": true }),
            ));
        }
        "session.shutdown" => {
            if let Some(u) = shutdown_usage(data, ctx) {
                b.events
                    .push(ev(id(":usage"), EventKind::Usage, String::new(), u));
            }
            ctx["run_out"] = json!(0);
            let kind = s(data, "shutdownType").unwrap_or("routine");
            b.events.push(ev(
                id(""),
                EventKind::SessionEnd,
                if kind == "error" {
                    format!(
                        "Session ended with an error: {}",
                        one_line(s(data, "errorReason").unwrap_or(""), 160)
                    )
                } else {
                    "Session ended".to_owned()
                },
                json!({ "shutdown_type": kind, "code_changes": data.get("codeChanges") }),
            ));
        }
        _ => {}
    }

    if patched || !b.events.is_empty() {
        b.sessions.push(patch);
    }
    b
}

/// `context` of `session.start`/`resume`, or the data of `session.context_changed`.
fn apply_context(c: &Value, patch: &mut SessionPatch) {
    patch.cwd = s(c, "cwd").map(str::to_owned);
    patch.git_branch = s(c, "branch").map(str::to_owned);
}

fn remember_quiet(ctx: &mut Value, call: &str) {
    let list = ctx
        .as_object_mut()
        .map(|o| o.entry("quiet").or_insert_with(|| json!([])));
    if let Some(Value::Array(a)) = list {
        // Bounded: a completion that never arrives must not grow the persisted context forever.
        if a.len() >= 32 {
            a.remove(0);
        }
        a.push(json!(call));
    }
}

/// Whether `call` was a quiet tool; forgets it either way.
fn forget_quiet(ctx: &mut Value, call: &str) -> bool {
    let Some(Value::Array(a)) = ctx.get_mut("quiet") else {
        return false;
    };
    let before = a.len();
    a.retain(|c| c.as_str() != Some(call));
    a.len() != before
}

fn tool_event(
    id: String,
    name: &str,
    call: &str,
    args: &Value,
    data: &Value,
    ev: &impl Fn(String, EventKind, String, Value) -> Event,
) -> Event {
    let path = s(args, "path").unwrap_or("");
    match name {
        "bash" | "powershell" | "shell" => {
            let cmd = s(args, "command").unwrap_or("");
            ev(
                id,
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({
                    "tool": name,
                    "command": cmd,
                    "description": args.get("description"),
                    "background": s(args, "mode") == Some("async") || args.get("detach") == Some(&json!(true)),
                    "tool_use_id": call,
                }),
            )
        }
        "edit" | "str_replace" => ev(
            id,
            EventKind::FileEdit,
            format!("Edit {path}"),
            json!({
                "tool": name, "path": path, "create": false,
                "edits": [{ "old_string": cap(s(args, "old_str").unwrap_or("")), "new_string": cap(s(args, "new_str").unwrap_or("")) }],
            }),
        ),
        "create" => ev(
            id,
            EventKind::FileEdit,
            format!("Create {path}"),
            json!({
                "tool": name, "path": path, "create": true,
                "edits": [{ "old_string": "", "new_string": cap(s(args, "file_text").unwrap_or("")) }],
            }),
        ),
        "str_replace_editor" if s(args, "command") != Some("view") => {
            let create = s(args, "command") == Some("create");
            let new = s(args, "new_str")
                .or_else(|| s(args, "file_text"))
                .unwrap_or("");
            ev(
                id,
                EventKind::FileEdit,
                format!("{} {path}", if create { "Create" } else { "Edit" }),
                json!({
                    "tool": name, "path": path, "create": create,
                    "edits": [{ "old_string": cap(s(args, "old_str").unwrap_or("")), "new_string": cap(new) }],
                }),
            )
        }
        "apply_patch" => {
            let patch = s(args, "input")
                .or_else(|| s(args, "patch"))
                .or_else(|| args.as_str())
                .unwrap_or("");
            let first = patch_paths(patch).into_iter().next().unwrap_or_default();
            ev(
                id,
                EventKind::FileEdit,
                format!("Patch {first}").trim().to_owned(),
                json!({ "tool": name, "path": first, "patch": cap(patch) }),
            )
        }
        "task" => {
            let kind = s(args, "agent_type").unwrap_or("agent");
            let desc = s(args, "description").unwrap_or("");
            ev(
                id,
                EventKind::SubagentStart,
                format!("{kind}: {}", one_line(desc, 160)),
                json!({ "tool": name, "input": args, "subagent": kind }),
            )
        }
        "ask_user" => {
            let raw = json!([{ "question": args.get("question"), "options": args.get("choices") }]);
            let questions = question::normalize(&raw, "question");
            let summary = if questions.is_empty() {
                "Asking you a question".to_owned()
            } else {
                format!("Asks: {}", one_line(&question::digest(&questions), 190))
            };
            ev(
                id,
                EventKind::PermissionRequest,
                summary,
                json!({ "tool": name, "questions": questions, "blocking": true, "answer_in": "terminal" }),
            )
        }
        _ => {
            if let Some(server) = s(data, "mcpServerName") {
                let tool = s(data, "mcpToolName").unwrap_or(name);
                return ev(
                    id,
                    EventKind::McpCall,
                    format!("{server} · {tool}"),
                    json!({ "tool": name, "server": server, "input": args }),
                );
            }
            let hint = s(args, "path")
                .or_else(|| s(args, "pattern"))
                .or_else(|| s(args, "url"))
                .or_else(|| s(args, "query"))
                .or_else(|| s(args, "description"))
                .unwrap_or("");
            let summary = if hint.is_empty() {
                name.to_owned()
            } else {
                format!("{name} {}", one_line(hint, 160))
            };
            ev(
                id,
                EventKind::ToolCall,
                summary,
                json!({ "tool": name, "input": args }),
            )
        }
    }
}

/// Files named in an `apply_patch` envelope (`*** Update File: <path>` and friends).
fn patch_paths(patch: &str) -> Vec<String> {
    patch
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                .iter()
                .find_map(|p| l.strip_prefix(p))
                .map(|p| p.trim().to_owned())
        })
        .collect()
}

/// Exit code from a `terminal` content block of a tool result.
fn exit_code(result: &Value) -> Option<i64> {
    result
        .get("contents")?
        .as_array()?
        .iter()
        .find_map(|c| c.get("exitCode").and_then(Value::as_i64))
}

/// Copilot's shell tool ends its output with `<exited with exit code N>` (or
/// `<shellId: … completed with exit code N>`).
fn exit_from_text(out: &str) -> Option<i64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"exit code (-?\d+)>\s*$").expect("valid regex"));
    re.captures(out.trim_end())?.get(1)?.as_str().parse().ok()
}

fn permission_summary(req: &Value) -> String {
    let what = match s(req, "kind").unwrap_or("") {
        "shell" | "commands" => {
            s(req, "fullCommandText").map(|c| format!("run {}", one_line(c, 160)))
        }
        "write" => s(req, "fileName").map(|f| format!("write {f}")),
        "read" => s(req, "path").map(|p| format!("read {p}")),
        "path" => req
            .get("paths")
            .and_then(Value::as_array)
            .and_then(|p| p.first())
            .and_then(Value::as_str)
            .map(|p| format!("access {p}")),
        "url" => s(req, "url").map(|u| format!("fetch {u}")),
        "mcp" => Some(format!(
            "use {} · {}",
            s(req, "serverName").unwrap_or("MCP"),
            s(req, "toolTitle")
                .or_else(|| s(req, "toolName"))
                .unwrap_or("tool")
        )),
        "custom-tool" | "hook" => s(req, "toolName").map(|t| format!("use {t}")),
        "memory" => Some("save a memory".to_owned()),
        _ => None,
    };
    match what {
        Some(w) => format!("Wants to {w}"),
        None => "Needs your approval".to_owned(),
    }
}

/// The approval details worth showing, in the field names the rules and UI read
/// (`command` for shell, `path` for files). Large bodies are capped.
fn permission_payload(req: &Value) -> Value {
    let kind = s(req, "kind").unwrap_or("");
    let mut p = json!({
        "kind": kind,
        "intention": req.get("intention"),
        "warning": req.get("warning"),
        "tool_use_id": req.get("toolCallId"),
    });
    match kind {
        "shell" | "commands" => p["command"] = json!(s(req, "fullCommandText")),
        "write" => {
            p["path"] = json!(s(req, "fileName"));
            p["diff"] = json!(s(req, "diff").map(cap));
        }
        "read" => p["path"] = json!(s(req, "path")),
        "path" => p["paths"] = req.get("paths").cloned().unwrap_or(Value::Null),
        "url" => p["url"] = json!(s(req, "url")),
        "mcp" => {
            p["server"] = json!(s(req, "serverName"));
            p["tool"] = json!(s(req, "toolName"));
        }
        "custom-tool" | "hook" => p["tool"] = json!(s(req, "toolName")),
        _ => {}
    }
    p
}

/// `session.shutdown` reports this run's per-model totals. Output tokens were already counted
/// per message, so only the rest is added. `None` when there is nothing new.
fn shutdown_usage(data: &Value, ctx: &Value) -> Option<Value> {
    let metrics = data.get("modelMetrics")?.as_object()?;
    let mut total = Usage::default();
    for m in metrics.values() {
        let u = m.get("usage").unwrap_or(m);
        total.input = total.input.saturating_add(i(u, "inputTokens"));
        total.output = total.output.saturating_add(i(u, "outputTokens"));
        total.cache_read = total.cache_read.saturating_add(i(u, "cacheReadTokens"));
        total.cache_write = total.cache_write.saturating_add(i(u, "cacheWriteTokens"));
    }
    let counted = ctx.get("run_out").and_then(Value::as_i64).unwrap_or(0);
    let usage = Usage {
        // Like the OpenAI-style APIs Copilot fronts, input includes cached reads; split them.
        input: (total.input - total.cache_read).max(0),
        output: (total.output - counted).max(0),
        cache_read: total.cache_read,
        cache_write: total.cache_write,
        context: i(data, "currentTokens"),
    };
    if usage == Usage::default() {
        return None;
    }
    let mut p = serde_json::to_value(usage).ok()?;
    p["model"] = json!(s(data, "currentModel")
        .map(str::to_owned)
        .or_else(|| metrics.keys().next().cloned()));
    Some(p)
}

/// Hooks add what the session log lacks or writes late: the end of each turn and the
/// "waiting for you" moments. Everything else the log already records, so those hooks only
/// update the session status (no duplicate events).
fn parse_hook(p: &Value, now: i64) -> Batch {
    let mut b = Batch::default();
    let Some(sid) = s(p, "sessionId")
        .or_else(|| s(p, "session_id"))
        .filter(|x| !x.is_empty())
    else {
        return b;
    };
    let event = s(p, "hook_event_name").unwrap_or("");
    let ts = p
        .get("timestamp")
        .and_then(Value::as_i64)
        .filter(|t| *t > 0)
        .unwrap_or(now);
    let mut patch = SessionPatch::new(sid, ID);
    patch.cwd = s(p, "cwd").map(str::to_owned);
    patch.ts = Some(ts);
    let hook_id = |suffix: &str| format!("cp:hook:{sid}:{suffix}:{ts}");

    match event {
        "sessionStart" | "userPromptSubmitted" => patch.status = Some(SessionStatus::Working),
        "sessionEnd" => patch.status = Some(SessionStatus::Ended),
        "agentStop" => b.events.push(Event::new(
            hook_id("stop"),
            sid,
            ID,
            ts,
            EventKind::Idle,
            "Finished its turn",
            json!({ "stop_reason": p.get("stopReason") }),
        )),
        "notification" | "Notification" => {
            let message = s(p, "message").unwrap_or("Copilot needs your attention");
            match s(p, "notification_type").unwrap_or("") {
                // The prompt itself arrives as `permission.requested` in the session log, with
                // its details; the hook only marks the session as waiting right away.
                "permission_prompt" => patch.status = Some(SessionStatus::Waiting),
                "elicitation_dialog" => b.events.push(Event::new(
                    hook_id("ask"),
                    sid,
                    ID,
                    ts,
                    EventKind::PermissionRequest,
                    one_line(message, 200),
                    json!({ "message": message, "title": p.get("title") }),
                )),
                _ => {}
            }
        }
        _ => {}
    }
    b.sessions.push(patch);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_code_from_shell_output() {
        assert_eq!(
            exit_from_text("1 failing\n<exited with exit code 1>"),
            Some(1)
        );
        assert_eq!(
            exit_from_text("ok\n<shellId: 3 completed with exit code 0>\n"),
            Some(0)
        );
        assert_eq!(exit_from_text("no marker"), None);
    }

    #[test]
    fn patch_paths_reads_envelope() {
        let p = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-x\n+y\n*** Add File: b.txt\n*** End Patch";
        assert_eq!(patch_paths(p), ["src/a.rs", "b.txt"]);
    }

    #[test]
    fn only_session_event_logs_are_tailed() {
        let root = PathBuf::from("/h/.copilot/session-state");
        let a = Copilot {
            root: Some(root.clone()),
        };
        assert!(a.is_log_file(&root.join("abc").join("events.jsonl")));
        assert!(!a.is_log_file(&root.join("abc").join("other.jsonl")));
        assert!(!a.is_log_file(&root.join("abc").join("x").join("events.jsonl")));
        assert!(!a.is_log_file(&root.join("legacy.jsonl")));
    }

    #[test]
    fn quiet_tools_leave_no_rows() {
        let a = Copilot::default();
        let path = PathBuf::from("/s/sid1/events.jsonl");
        let mut ctx = Value::Null;
        let start = json!({ "type": "tool.execution_start", "id": "e1", "timestamp": "2026-12-11T10:00:00Z",
            "data": { "toolCallId": "c1", "toolName": "report_intent", "arguments": { "intent": "x" } } });
        let done = json!({ "type": "tool.execution_complete", "id": "e2", "timestamp": "2026-12-11T10:00:01Z",
            "data": { "toolCallId": "c1", "success": true, "result": { "content": "Intent logged" } } });
        assert!(a
            .parse_line(&path, &start.to_string(), &mut ctx)
            .events
            .is_empty());
        assert!(a
            .parse_line(&path, &done.to_string(), &mut ctx)
            .events
            .is_empty());
        assert_eq!(ctx["quiet"], json!([]));
    }

    #[test]
    fn hooks_never_panic_on_odd_payloads() {
        for p in [
            json!(null),
            json!([]),
            json!({ "sessionId": 5 }),
            json!({ "sessionId": "" }),
            json!({ "sessionId": "s", "timestamp": "soon", "hook_event_name": "agentStop" }),
        ] {
            let _ = parse_hook(&p, 1);
        }
    }
}
