//! Gemini CLI adapter.
//!
//! Sources:
//! - chat recordings: `~/.gemini/tmp/<project>/chats/session-<ts>-<short-id>.jsonl`, and
//!   subagent runs in `chats/<parent-session-id>/<subagent-session-id>.jsonl`. `<project>` is a
//!   slug of the folder name (older versions: a SHA-256 hash); `~/.gemini/projects.json` maps
//!   folders to slugs. `GEMINI_CLI_HOME` moves `~/.gemini`.
//! - hooks: `fleetperch hook gemini` (permission waits, finished turns, session start and end).
//!
//! The chat file is append-only JSONL (Gemini CLI 0.39+; `$patch` records since 0.64):
//! - the first line is metadata: `{sessionId, projectHash, startTime, lastUpdated, kind}`;
//! - a message line has an `id` and a `type` (`user`, `gemini`, `info`, `warning`, `error`). A
//!   message is re-appended in full, with the same `id`, whenever its tokens or tool calls
//!   change: event IDs derive from message and tool-call ids, so repeats collapse;
//! - `{"$patch": …}` updates messages (tool results), `{"$set": …}` updates metadata and
//!   `{"$rewindTo": id}` truncates history. FleetPerch keeps what it already showed.
//!
//! Whole-file `session-*.json` recordings from before 0.39 are not read (Gemini CLI migrates
//! them to JSONL when such a session is resumed). Unknown records are ignored.
//! Verified 2026-12-11 against gemini-cli `main` (v0.73), `chatRecordingService.ts`.

use crate::util::{cap, flatten_text, i, one_line, s};
use crate::Adapter;
use fleetperch_core::{parse_ts, Batch, Event, EventKind, SessionPatch, SessionStatus, Usage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ID: &str = "gemini";

/// Gemini CLI's shell tool.
pub const SHELL_TOOL: &str = "run_shell_command";

#[derive(Default)]
pub struct Gemini {
    /// Override of the `~/.gemini` folder, for tests.
    pub home: Option<PathBuf>,
}

impl Gemini {
    fn gemini_dir(&self) -> Option<PathBuf> {
        if let Some(h) = &self.home {
            return Some(h.clone());
        }
        std::env::var_os("GEMINI_CLI_HOME")
            .map(PathBuf::from)
            .or_else(dirs::home_dir)
            .map(|h| h.join(".gemini"))
    }
}

impl Adapter for Gemini {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Gemini CLI"
    }

    fn log_roots(&self) -> Vec<PathBuf> {
        self.gemini_dir()
            .map(|d| vec![d.join("tmp")])
            .unwrap_or_default()
    }

    fn is_log_file(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "jsonl") && chats_dir(path).is_some()
    }

    fn parse_line(&self, path: &Path, line: &str, ctx: &mut Value) -> Batch {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            return Batch::default();
        };
        if !rec.is_object() {
            return Batch::default();
        }
        if ctx.get("cwd").is_none() {
            ctx["cwd"] = project_folder(path).map_or(Value::Bool(false), |p| json!(p));
        }
        parse_record(path, &rec, ctx)
    }

    fn handle_hook(&self, payload: &Value, now: i64) -> Batch {
        parse_hook(payload, now)
    }
}

/// The `chats` folder a recording lives in: its parent (main sessions) or grandparent
/// (subagent runs).
fn chats_dir(path: &Path) -> Option<&Path> {
    let parent = path.parent()?;
    if parent.file_name()? == "chats" {
        return Some(parent);
    }
    let grand = parent.parent()?;
    (grand.file_name()? == "chats").then_some(grand)
}

/// The session a subagent recording belongs to (its folder is named after the parent session).
fn parent_session(path: &Path) -> Option<String> {
    let parent = path.parent()?;
    (parent.file_name()? != "chats")
        .then(|| parent.file_name()?.to_str().map(str::to_owned))
        .flatten()
}

/// The project folder of a recording, from `~/.gemini/projects.json` (`{"projects": {path: slug}}`).
fn project_folder(path: &Path) -> Option<String> {
    let project_dir = chats_dir(path)?.parent()?;
    let slug = project_dir.file_name()?.to_str()?;
    let gemini_dir = project_dir.parent()?.parent()?;
    let text = std::fs::read_to_string(gemini_dir.join("projects.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.get("projects")?
        .as_object()?
        .iter()
        .find(|(_, s)| s.as_str() == Some(slug))
        .map(|(folder, _)| folder.clone())
}

/// Keep at most this many tool names per file in the parser context.
const MAX_TOOL_NAMES: usize = 256;

fn parse_record(path: &Path, rec: &Value, ctx: &mut Value) -> Batch {
    let mut b = Batch::default();

    // Metadata line: no `id`, has `sessionId`.
    if rec.get("id").is_none() && rec.get("$patch").is_none() {
        if let Some(sid) = s(rec, "sessionId") {
            let subagent = s(rec, "kind") == Some("subagent");
            let session = match (subagent, parent_session(path)) {
                (true, Some(parent)) => {
                    ctx["run"] = json!(sid);
                    parent
                }
                _ => sid.to_owned(),
            };
            ctx["sid"] = json!(session);
            let ts = s(rec, "startTime").and_then(parse_ts).unwrap_or(0);
            if ts > 0 && !subagent {
                let mut p = patch(path, &session, ctx, ts);
                p.title = None;
                b.sessions.push(p);
                b.events.push(Event::new(
                    start_id(&session),
                    session.as_str(),
                    ID,
                    ts,
                    EventKind::SessionStart,
                    "Session started",
                    json!({}),
                ));
            }
        }
        return b;
    }

    let Some(sid) = ctx.get("sid").and_then(Value::as_str).map(str::to_owned) else {
        return b; // no metadata line yet: not a chat recording we understand
    };

    if let Some(p) = rec.get("$patch") {
        // Tool results arrive as patches on an earlier message.
        let mut updates: Vec<&Value> = vec![p];
        if let Some(arr) = p.get("updates").and_then(Value::as_array) {
            updates.extend(arr);
        }
        let ts = ctx.get("last_ts").and_then(Value::as_i64).unwrap_or(0);
        for u in updates {
            for call in u
                .get("toolCalls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(e) = tool_result(&sid, call, ts, ctx) {
                    b.events.push(e);
                }
            }
        }
        tag_subagent(&mut b, ctx);
        return b;
    }

    let (Some(mid), Some(ty)) = (s(rec, "id"), s(rec, "type")) else {
        return b;
    };
    let Some(ts) = s(rec, "timestamp").and_then(parse_ts) else {
        return b;
    };
    ctx["last_ts"] = json!(ts);
    let mut p = patch(path, &sid, ctx, ts);
    let ev = |id: String, kind, summary: String, payload: Value| {
        Event::new(id, sid.as_str(), ID, ts, kind, summary, payload)
    };

    match ty {
        "user" => {
            let shown = s(rec, "displayContent").map(str::to_owned);
            let text =
                shown.unwrap_or_else(|| part_text(rec.get("content").unwrap_or(&Value::Null)));
            let text = text.trim();
            if !text.is_empty() {
                if ctx.get("titled").is_none() && ctx.get("run").is_none() {
                    p.title = Some(one_line(text, 120));
                    ctx["titled"] = json!(true);
                }
                b.events.push(ev(
                    format!("gm:{sid}:{mid}"),
                    EventKind::Prompt,
                    one_line(text, 200),
                    json!({ "text": cap(text) }),
                ));
            }
        }
        "gemini" => {
            p.model = s(rec, "model").map(str::to_owned);
            for (n, t) in rec
                .get("thoughts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let subject = s(t, "subject").unwrap_or("");
                let desc = s(t, "description").unwrap_or("");
                let text = format!("{subject}\n{desc}");
                if text.trim().is_empty() {
                    continue;
                }
                b.events.push(ev(
                    format!("gm:{sid}:{mid}:th:{n}"),
                    EventKind::Thinking,
                    one_line(if subject.is_empty() { desc } else { subject }, 200),
                    json!({ "text": cap(text.trim()) }),
                ));
            }
            let text = part_text(rec.get("content").unwrap_or(&Value::Null));
            if !text.trim().is_empty() {
                b.events.push(ev(
                    format!("gm:{sid}:{mid}:text"),
                    EventKind::AssistantMessage,
                    one_line(&text, 200),
                    json!({ "text": cap(&text) }),
                ));
            }
            for call in rec
                .get("toolCalls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                b.events.extend(tool_call(&sid, call, ts, ctx));
                if let Some(e) = tool_result(&sid, call, ts, ctx) {
                    b.events.push(e);
                }
            }
            if let Some(t) = rec.get("tokens").filter(|t| t.is_object()) {
                let input = i(t, "input");
                let cached = i(t, "cached");
                let usage = Usage {
                    // Gemini's input (promptTokenCount) includes cached tokens; split them.
                    input: (input - cached).max(0),
                    // Thinking tokens are billed as output.
                    output: i(t, "output") + i(t, "thoughts"),
                    cache_read: cached,
                    cache_write: 0,
                    context: input,
                };
                if usage != Usage::default() {
                    let mut payload = serde_json::to_value(usage).unwrap_or(Value::Null);
                    payload["model"] = rec.get("model").cloned().unwrap_or(Value::Null);
                    b.events.push(ev(
                        format!("gm:{sid}:{mid}:usage"),
                        EventKind::Usage,
                        String::new(),
                        payload,
                    ));
                }
            }
        }
        "error" => {
            let text = part_text(rec.get("content").unwrap_or(&Value::Null));
            b.events.push(ev(
                format!("gm:{sid}:{mid}"),
                EventKind::Error,
                one_line(
                    if text.trim().is_empty() {
                        "Gemini CLI error"
                    } else {
                        &text
                    },
                    200,
                ),
                json!({ "text": cap(&text) }),
            ));
        }
        "warning" => {
            let text = part_text(rec.get("content").unwrap_or(&Value::Null));
            if !text.trim().is_empty() {
                b.events.push(ev(
                    format!("gm:{sid}:{mid}"),
                    EventKind::AssistantMessage,
                    one_line(&text, 200),
                    json!({ "text": cap(&text), "system": true }),
                ));
            }
        }
        _ => {} // `info` and future types: not shown
    }
    tag_subagent(&mut b, ctx);
    b.sessions.push(p);
    b
}

fn start_id(sid: &str) -> String {
    format!("gm:{sid}:start")
}

fn patch(path: &Path, sid: &str, ctx: &Value, ts: i64) -> SessionPatch {
    let mut p = SessionPatch::new(sid, ID);
    p.ts = Some(ts);
    p.cwd = ctx.get("cwd").and_then(Value::as_str).map(str::to_owned);
    if ctx.get("run").is_none() {
        p.source_path = Some(path.to_string_lossy().into_owned());
    }
    p
}

/// Mark events of a subagent recording, the way the Claude Code adapter does.
fn tag_subagent(b: &mut Batch, ctx: &Value) {
    let Some(run) = ctx.get("run").and_then(Value::as_str) else {
        return;
    };
    for e in &mut b.events {
        if let Some(o) = e.payload.as_object_mut() {
            o.insert("subagent".into(), json!("subagent"));
            o.insert("subagent_run".into(), json!(run));
        }
    }
}

/// Text of a `PartListUnion`: a string, a part (`{text}`), or a list of them.
fn part_text(v: &Value) -> String {
    match v {
        Value::Object(_) => s(v, "text").unwrap_or_default().to_owned(),
        other => flatten_text(other),
    }
}

fn tool_call_id(sid: &str, tid: &str) -> String {
    format!("gm:{sid}:tool:{tid}")
}

/// The call itself (plus an approval wait when the recording shows one).
fn tool_call(sid: &str, call: &Value, ts: i64, ctx: &mut Value) -> Vec<Event> {
    let (Some(tid), Some(name)) = (s(call, "id"), s(call, "name")) else {
        return Vec::new();
    };
    remember_tool(ctx, tid, name);
    let args = call.get("args").cloned().unwrap_or(Value::Null);
    let id = tool_call_id(sid, tid);
    let ev = |id: String, kind, summary: String, payload: Value| {
        Event::new(id, sid, ID, ts, kind, summary, payload)
    };
    let mut out = Vec::new();
    let main = match name {
        SHELL_TOOL => {
            let cmd = s(&args, "command").unwrap_or("");
            ev(
                id.clone(),
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({ "tool": name, "command": cmd, "cwd": args.get("dir_path").or_else(|| args.get("directory")), "description": args.get("description") }),
            )
        }
        "write_file" | "replace" => {
            let path = s(&args, "file_path").unwrap_or("");
            let edits = if name == "write_file" {
                json!([{ "old_string": "", "new_string": cap(s(&args, "content").unwrap_or("")) }])
            } else {
                json!([{ "old_string": cap(s(&args, "old_string").unwrap_or("")), "new_string": cap(s(&args, "new_string").unwrap_or("")) }])
            };
            ev(
                id.clone(),
                EventKind::FileEdit,
                format!("{name} {path}"),
                json!({ "tool": name, "path": path, "edits": edits, "create": name == "write_file" }),
            )
        }
        _ => {
            let label = s(call, "displayName").unwrap_or(name);
            let detail = s(call, "description")
                .filter(|d| !d.is_empty())
                .map(|d| format!("{label} · {}", one_line(d, 160)))
                .unwrap_or_else(|| label.to_owned());
            ev(
                id.clone(),
                EventKind::ToolCall,
                detail,
                json!({ "tool": name, "input": args }),
            )
        }
    };
    out.push(main);
    if s(call, "status") == Some("awaiting_approval") {
        out.push(ev(
            format!("{id}:approval"),
            EventKind::PermissionRequest,
            format!("Wants to use {name}"),
            json!({ "tool": name, "input": call.get("args") }),
        ));
    }
    out
}

/// The result, once the call has finished (status or a result is present).
fn tool_result(sid: &str, call: &Value, ts: i64, ctx: &Value) -> Option<Event> {
    let tid = s(call, "id")?;
    let status = s(call, "status");
    let result = call.get("result").filter(|r| !r.is_null());
    let done = matches!(status, Some("success" | "error" | "cancelled"));
    if !done && result.is_none() {
        return None;
    }
    let name = s(call, "name")
        .or_else(|| ctx.get("tools")?.get(tid)?.as_str())
        .unwrap_or("tool");
    let output = match call.get("resultDisplay") {
        Some(Value::String(d)) if !d.is_empty() => d.clone(),
        _ => result.map(result_text).unwrap_or_default(),
    };
    let is_error = status == Some("error");
    let summary = match status {
        Some("error") => format!("{name} failed"),
        Some("cancelled") => format!("{name} cancelled"),
        _ => format!("{name} done"),
    };
    Some(
        Event::new(
            format!("{}:result", tool_call_id(sid, tid)),
            sid,
            ID,
            ts,
            EventKind::ToolResult,
            summary,
            json!({ "output": cap(&output), "is_error": is_error, "status": status, "tool_use_id": tid }),
        )
        .with_parent(tool_call_id(sid, tid)),
    )
}

/// Readable text of a tool result: `functionResponse.response.{output,error}` parts, or text.
fn result_text(v: &Value) -> String {
    let parts: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    parts
        .into_iter()
        .filter_map(|p| match p {
            Value::String(s) => Some(s.clone()),
            _ => {
                if let Some(r) = p.get("functionResponse").and_then(|f| f.get("response")) {
                    s(r, "output")
                        .or_else(|| s(r, "error"))
                        .map(str::to_owned)
                        .or_else(|| Some(r.to_string()))
                } else {
                    s(p, "text").map(str::to_owned)
                }
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn remember_tool(ctx: &mut Value, tid: &str, name: &str) {
    if !ctx.get("tools").is_some_and(Value::is_object) {
        ctx["tools"] = json!({});
    }
    if let Some(tools) = ctx.get_mut("tools").and_then(Value::as_object_mut) {
        if tools.len() >= MAX_TOOL_NAMES {
            tools.clear();
        }
        tools.insert(tid.to_owned(), json!(name));
    }
}

/// Gemini CLI hook payloads (`hook_event_name`): attention and lifecycle only. Tool activity
/// comes from the chat recording.
fn parse_hook(p: &Value, now: i64) -> Batch {
    let mut b = Batch::default();
    let Some(sid) = s(p, "session_id").filter(|s| !s.is_empty()) else {
        return b;
    };
    let event = s(p, "hook_event_name").unwrap_or("");
    let mut patch = SessionPatch::new(sid, ID);
    patch.cwd = s(p, "cwd").map(str::to_owned);
    patch.source_path = s(p, "transcript_path")
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    patch.ts = Some(now);
    let hook_id = |suffix: &str| format!("gm:hook:{sid}:{event}:{now}:{suffix}");
    let ev = |id: String, kind, summary: String, payload: Value| {
        Event::new(id, sid, ID, now, kind, summary, payload)
    };
    match event {
        "SessionStart" => b.events.push(ev(
            start_id(sid),
            EventKind::SessionStart,
            format!("Session started ({})", s(p, "source").unwrap_or("startup")),
            json!({ "source": p.get("source") }),
        )),
        "SessionEnd" => b.events.push(ev(
            hook_id("end"),
            EventKind::SessionEnd,
            format!("Session ended ({})", s(p, "reason").unwrap_or("exit")),
            json!({ "reason": p.get("reason") }),
        )),
        "BeforeAgent" => patch.status = Some(SessionStatus::Working),
        "AfterAgent" => {
            let reply = s(p, "prompt_response").unwrap_or("");
            b.events.push(ev(
                hook_id("idle"),
                EventKind::Idle,
                if reply.trim().is_empty() {
                    "Turn finished".to_owned()
                } else {
                    one_line(reply, 200)
                },
                json!({}),
            ));
        }
        "Notification" => {
            let message = s(p, "message").unwrap_or("Gemini CLI needs your attention");
            b.events.push(ev(
                hook_id("perm"),
                EventKind::PermissionRequest,
                one_line(message, 200),
                json!({ "message": message, "type": p.get("notification_type"), "details": p.get("details") }),
            ));
        }
        _ => return b,
    }
    b.sessions.push(patch);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_core::store::Store;

    fn fixture() -> (PathBuf, PathBuf) {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gemini-cli");
        let home = base.join("home");
        let file = home.join("tmp/demo-project/chats/session-2026-12-10T10-00-11111111.jsonl");
        (home, file)
    }

    fn parse_file(a: &Gemini, path: &Path, text: &str, ctx: &mut Value) -> Batch {
        let mut b = Batch::default();
        for line in text.lines() {
            b.extend(a.parse_line(path, line, ctx));
        }
        b
    }

    #[test]
    fn parses_fixture() {
        let (home, file) = fixture();
        let a = Gemini {
            home: Some(home.clone()),
        };
        assert!(a.is_log_file(&file));
        assert_eq!(a.log_roots(), vec![home.join("tmp")]);
        let text = std::fs::read_to_string(&file).unwrap();
        let mut ctx = Value::Null;
        let b = parse_file(&a, &file, &text, &mut ctx);

        let sid = "11111111-1111-4111-8111-111111111111";
        let kinds: Vec<(&str, EventKind)> =
            b.events.iter().map(|e| (e.id.as_str(), e.kind)).collect();
        let has = |id: &str, k: EventKind| kinds.contains(&(id, k));
        assert!(has(&format!("gm:{sid}:start"), EventKind::SessionStart));
        assert!(has(&format!("gm:{sid}:u1"), EventKind::Prompt));
        assert!(has(&format!("gm:{sid}:g1:th:0"), EventKind::Thinking));
        assert!(has(&format!("gm:{sid}:tool:t1"), EventKind::CommandExec));
        assert!(has(
            &format!("gm:{sid}:tool:t1:result"),
            EventKind::ToolResult
        ));
        assert!(has(&format!("gm:{sid}:tool:t2"), EventKind::FileEdit));
        assert!(has(
            &format!("gm:{sid}:tool:t2:result"),
            EventKind::ToolResult
        ));
        assert!(has(&format!("gm:{sid}:tool:t3"), EventKind::ToolCall));
        assert!(has(
            &format!("gm:{sid}:g2:text"),
            EventKind::AssistantMessage
        ));
        assert!(has(&format!("gm:{sid}:g1:usage"), EventKind::Usage));
        assert!(has(&format!("gm:{sid}:e1"), EventKind::Error));

        let cmd = b
            .events
            .iter()
            .find(|e| e.kind == EventKind::CommandExec)
            .unwrap();
        assert_eq!(cmd.payload["command"], "cargo test --workspace");
        let res = b
            .events
            .iter()
            .find(|e| e.id == format!("gm:{sid}:tool:t1:result"))
            .unwrap();
        assert_eq!(
            res.parent_id.as_deref(),
            Some(format!("gm:{sid}:tool:t1").as_str())
        );
        assert_eq!(res.payload["output"], "test result: ok. 3 passed");
        // Tool result delivered by a `$patch`, named from the earlier call.
        let patched = b
            .events
            .iter()
            .find(|e| e.id == format!("gm:{sid}:tool:t3:result"))
            .unwrap();
        assert_eq!(patched.summary, "read_file done");
        assert_eq!(patched.payload["output"], "fn main() {}");

        let usage = b
            .events
            .iter()
            .find(|e| e.kind == EventKind::Usage)
            .unwrap();
        assert_eq!(usage.payload["input"], 1000);
        assert_eq!(usage.payload["cache_read"], 200);
        assert_eq!(usage.payload["output"], 80);

        let session = b.sessions.iter().find(|p| p.title.is_some()).unwrap();
        assert_eq!(session.title.as_deref(), Some("Make the tests pass"));
        assert_eq!(session.cwd.as_deref(), Some("/home/user/demo-project"));
        assert!(b
            .sessions
            .iter()
            .any(|p| p.model.as_deref() == Some("gemini-3-pro")));
    }

    #[test]
    fn reappended_messages_do_not_duplicate_and_chunking_is_irrelevant() {
        let (home, file) = fixture();
        let a = Gemini { home: Some(home) };
        let text = std::fs::read_to_string(&file).unwrap();
        let mut st = Store::open_in_memory().unwrap();
        let mut ctx = Value::Null;
        let first = st
            .ingest(parse_file(&a, &file, &text, &mut ctx), 0)
            .unwrap();
        let n = first.events.len();
        assert!(n > 5);
        // Re-reading the file (e.g. after a restart without saved offsets) adds nothing.
        let mut ctx2 = Value::Null;
        let again = st
            .ingest(parse_file(&a, &file, &text, &mut ctx2), 0)
            .unwrap();
        assert!(again.events.is_empty());
        // Usage counted once although message g1 appears three times.
        let sid = "11111111-1111-4111-8111-111111111111";
        let s = st.session(sid).unwrap().unwrap();
        assert_eq!(s.tokens_in, 1000 + 1500);
        // Line by line in a fresh context gives the same events as the whole file.
        let mut ctx3 = Value::Null;
        let mut ids: Vec<String> = Vec::new();
        for line in text.lines() {
            ids.extend(
                a.parse_line(&file, line, &mut ctx3)
                    .events
                    .into_iter()
                    .map(|e| e.id),
            );
        }
        let mut whole: Vec<String> = parse_file(&a, &file, &text, &mut Value::Null)
            .events
            .into_iter()
            .map(|e| e.id)
            .collect();
        ids.dedup();
        whole.dedup();
        assert_eq!(ids, whole);
    }

    #[test]
    fn subagent_recording_joins_parent_session() {
        let (home, _) = fixture();
        let a = Gemini {
            home: Some(home.clone()),
        };
        let file = home.join(
            "tmp/demo-project/chats/11111111-1111-4111-8111-111111111111/33333333-3333-4333-8333-333333333333.jsonl",
        );
        assert!(a.is_log_file(&file));
        let text = std::fs::read_to_string(&file).unwrap();
        let b = parse_file(&a, &file, &text, &mut Value::Null);
        assert!(!b.events.is_empty());
        for e in &b.events {
            assert_eq!(e.session_id, "11111111-1111-4111-8111-111111111111");
            assert_eq!(
                e.payload["subagent_run"],
                "33333333-3333-4333-8333-333333333333"
            );
        }
        assert!(b
            .sessions
            .iter()
            .all(|p| p.source_path.is_none() && p.title.is_none()));
    }

    #[test]
    fn tolerates_garbage() {
        let a = Gemini::default();
        let p = Path::new("/x/.gemini/tmp/p/chats/session-a.jsonl");
        let mut ctx = Value::Null;
        for line in [
            "",
            "not json",
            "[]",
            "42",
            r#"{"id":"m","type":"user","content":"before metadata"}"#,
            r#"{"sessionId":"s"}"#,
            r#"{"id":"m","type":"gemini","timestamp":"bad"}"#,
            r#"{"id":"m","type":"gemini","timestamp":"2026-12-10T10:00:00Z","toolCalls":[{"id":1},"x",{"name":"n"}],"tokens":"x","thoughts":{}}"#,
            r#"{"$patch":{"updates":"nope","toolCalls":[{"id":"zz","result":"ok"}]}}"#,
            r#"{"$rewindTo":"m"}"#,
            r#"{"$set":{"lastUpdated":"2026-12-10T10:00:00Z"}}"#,
            r#"{"id":"m2","type":"brand_new","timestamp":"2026-12-10T10:00:00Z"}"#,
        ] {
            let _ = a.parse_line(p, line, &mut ctx);
        }
        assert!(!a.is_log_file(Path::new("/x/.gemini/tmp/p/logs.json")));
        assert!(!a.is_log_file(Path::new("/x/.gemini/tmp/p/checkpoint-a.json")));
    }

    #[test]
    fn hooks_map_attention_and_lifecycle() {
        let a = Gemini::default();
        let base = json!({ "session_id": "s1", "cwd": "/home/user/p", "transcript_path": "" });
        let with = |event: &str, extra: Value| {
            let mut v = base.clone();
            v["hook_event_name"] = json!(event);
            if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            a.handle_hook(&v, 1000)
        };
        let n = with(
            "Notification",
            json!({ "notification_type": "ToolPermission", "message": "Allow run_shell_command?" }),
        );
        assert_eq!(n.events[0].kind, EventKind::PermissionRequest);
        assert_eq!(n.sessions[0].source_path, None);
        assert_eq!(
            with("AfterAgent", json!({ "prompt_response": "Done." })).events[0].kind,
            EventKind::Idle
        );
        let start = with("SessionStart", json!({ "source": "startup" }));
        assert_eq!(
            start.events[0].id, "gm:s1:start",
            "same id as the recording's start"
        );
        assert_eq!(
            with("SessionEnd", json!({})).events[0].kind,
            EventKind::SessionEnd
        );
        let before = with("BeforeAgent", json!({ "prompt": "x" }));
        assert!(before.events.is_empty());
        assert_eq!(before.sessions[0].status, Some(SessionStatus::Working));
        assert!(with("BeforeTool", json!({})).is_empty());
        assert!(a
            .handle_hook(&json!({ "hook_event_name": "AfterAgent" }), 1)
            .is_empty());
    }
}
