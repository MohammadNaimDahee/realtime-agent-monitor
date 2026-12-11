//! Claude Code adapter.
//!
//! Sources:
//! - transcripts: `~/.claude/projects/<cwd-slug>/<session-id>.jsonl` (full content, near real-time)
//! - hooks: `fleetperch hook claude-code` (attention signals: Notification, Stop, SessionStart/End, …)
//!
//! Record shapes observed 2026-12-10 (Claude Code 2.x). Formats drift: unknown records are ignored.

use crate::util::{cap, flatten_text, i, one_line, own_words, s, strip_injected};
use crate::{Adapter, SessionTools};
use fleetperch_core::{
    parse_ts, question, Batch, Event, EventKind, SessionPatch, SessionStatus, Usage,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Claude Code's tool for asking the user multiple-choice questions.
pub const ASK_TOOL: &str = "AskUserQuestion";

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

    fn known_subagents(&self) -> Vec<String> {
        // User-level agent definitions: ~/.claude/agents/<name>.md.
        self.log_roots()
            .first()
            .and_then(|r| r.parent())
            .map(|b| agent_names(&b.join("agents")))
            .unwrap_or_default()
    }

    fn project_subagents(&self, project: &Path) -> Vec<String> {
        // Project-level agent definitions: <project>/.claude/agents/<name>.md.
        agent_names(&project.join(".claude").join("agents"))
    }

    fn session_tools(&self, source: &Path) -> Option<SessionTools> {
        let main = available_tools(source, true)?;
        // Subagent runs: <project>/<session>/subagents/agent-<run>.jsonl.
        let mut runs = std::collections::BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(source.with_extension("").join("subagents")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "jsonl") {
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                    let run = stem.strip_prefix("agent-").unwrap_or(stem).to_owned();
                    if let Some(t) = available_tools(&p, false) {
                        runs.insert(run, t);
                    }
                }
            }
        }
        Some(SessionTools { main, runs })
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

/// Tools available in one transcript: the latest `prompt_snapshot` (tools loaded up front) plus
/// the net of `deferred_tools_delta` records (tools loaded on demand, e.g. MCP). Only tool names
/// are read. `main_only` skips sidechain records (a session file's own subagent lines).
/// `None` when the transcript records neither (older Claude Code versions).
fn available_tools(path: &Path, main_only: bool) -> Option<Vec<String>> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).ok()?;
    let mut loaded: Option<Vec<String>> = None;
    let mut deferred = std::collections::BTreeSet::new();
    let mut seen = false;
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        // Cheap pre-filter: these records are rare; skip parsing everything else.
        if !line.contains("prompt_snapshot") && !line.contains("deferred_tools_delta") {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if main_only && rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(a) = rec.get("attachment") else {
            continue;
        };
        let names = |key: &str| -> Vec<String> {
            a.get(key)
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(|x| x.as_str().or_else(|| s(x, "name")))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        match s(a, "type") {
            Some("prompt_snapshot") if a.get("tools").is_some_and(Value::is_array) => {
                loaded = Some(names("tools"));
                seen = true;
            }
            Some("deferred_tools_delta") => {
                deferred.extend(names("addedNames"));
                for n in names("removedNames") {
                    deferred.remove(&n);
                }
                seen = true;
            }
            _ => {}
        }
    }
    if !seen {
        return None;
    }
    let mut all: Vec<String> = loaded.unwrap_or_default();
    all.extend(deferred);
    all.sort();
    all.dedup();
    Some(all)
}

/// Names of the subagents defined in a Claude Code agents folder: one `<name>.md` per agent,
/// whose frontmatter `name:` wins over the file name. Only names are read.
fn agent_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .filter_map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let front_name = text
                .strip_prefix("---")
                .and_then(|t| t.split("\n---").next())
                .and_then(|fm| {
                    fm.lines()
                        .find_map(|l| l.trim().strip_prefix("name:"))
                        .map(|n| n.trim().trim_matches(['"', '\'']).to_owned())
                })
                .filter(|n| !n.is_empty());
            front_name.or_else(|| e.path().file_stem()?.to_str().map(str::to_owned))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Which subagent run a transcript file belongs to.
struct SubagentRun {
    /// Its type, e.g. `Explore` or a user-defined agent name.
    name: String,
    /// Stable id of this run (from the file name `agent-<id>.jsonl`).
    run: String,
    /// What it was asked to do, when the metadata says.
    description: Option<String>,
    /// Event id of the main session's tool call that launched it.
    launch: Option<String>,
}

/// Subagent transcripts live in `<project>/<session>/subagents/agent-<id>.jsonl`, next to an
/// `agent-<id>.meta.json` whose `agentType` names the subagent (e.g. `Explore`). The metadata is
/// read once per file and cached in the file's context; main-session files return `None`.
fn subagent_run(path: &Path, ctx: &mut Value) -> Option<SubagentRun> {
    let dir = path.parent()?;
    if dir.file_name()? != "subagents" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let run = stem.strip_prefix("agent-").unwrap_or(stem).to_owned();
    if let Some(n) = ctx.get("subagent").and_then(Value::as_str) {
        return Some(SubagentRun {
            name: n.to_owned(),
            run,
            description: ctx
                .get("subagent_desc")
                .and_then(Value::as_str)
                .map(str::to_owned),
            launch: ctx
                .get("subagent_launch")
                .and_then(Value::as_str)
                .map(str::to_owned),
        });
    }
    let meta = std::fs::read(dir.join(format!("{stem}.meta.json")))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let name = meta.as_ref().and_then(|v| {
        v.get("agentType")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    });
    let description = meta
        .as_ref()
        .and_then(|v| v.get("description").and_then(Value::as_str))
        .map(|d| one_line(d, 160));
    let launch = meta
        .as_ref()
        .and_then(|v| v.get("toolUseId").and_then(Value::as_str))
        .filter(|t| !t.is_empty())
        .map(|t| format!("cc:tool:{t}"));
    match name {
        Some(n) => {
            ctx["subagent"] = json!(n);
            if let Some(d) = &description {
                ctx["subagent_desc"] = json!(d);
            }
            if let Some(l) = &launch {
                ctx["subagent_launch"] = json!(l);
            }
            Some(SubagentRun {
                name: n,
                run,
                description,
                launch,
            })
        }
        // Metadata not written (yet): label it generically and look again on the next line.
        None => Some(SubagentRun {
            name: "subagent".to_owned(),
            run,
            description: None,
            launch: None,
        }),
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
    // A subagent may run on another model: only the main agent's model names the session.
    if ty == "assistant"
        && !sidechain
        && path.parent().and_then(|d| d.file_name()) != Some("subagents".as_ref())
    {
        patch.model = s(&msg, "model")
            .filter(|m| !m.starts_with('<'))
            .map(str::to_owned);
    }

    let subagent = subagent_run(path, ctx);
    // A message from another agent (a subagent's report or a teammate's message) arrives as a
    // user record whose `origin` is `{kind: "peer", from: <run id>, name, handback}`.
    let peer = rec
        .get("origin")
        .filter(|o| s(o, "kind") == Some("peer"))
        .and_then(|o| {
            let from = s(o, "from").or_else(|| s(o, "senderTaskId"))?;
            Some(json!({
                "from": from,
                "name": s(o, "name"),
                "handback": o.get("handback").and_then(Value::as_bool).unwrap_or(false),
            }))
        });
    let base = |idx: usize| format!("cc:{uuid}:{idx}");
    let mk = |id: String, kind: EventKind, summary: String, payload: Value| {
        let mut payload = payload;
        if sidechain {
            payload["sidechain"] = json!(true);
        }
        if let (Some(p), EventKind::Prompt) = (&peer, kind) {
            payload["peer_from"] = p["from"].clone();
            payload["peer_name"] = p["name"].clone();
            payload["peer_handback"] = p["handback"].clone();
        }
        if let Some(r) = &subagent {
            payload["subagent"] = json!(r.name);
            payload["subagent_run"] = json!(r.run);
            if let Some(d) = &r.description {
                payload["subagent_desc"] = json!(d);
            }
            if let Some(l) = &r.launch {
                payload["subagent_launch"] = json!(l);
            }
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
    // Summarize by the user's own words; a prompt that is only a paste falls back to the paste.
    let own = own_words(raw);
    let summary = if own.is_empty() {
        one_line(&text, 200)
    } else {
        one_line(&own, 200)
    };
    Some(mk(
        id,
        EventKind::Prompt,
        summary,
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
        // A subagent hands its final report back to the main agent through this tool: it is
        // the subagent's answer, so record it as its message.
        "SubagentHandback" => {
            let text = s(&input, "message").unwrap_or("");
            mk(
                id,
                EventKind::AssistantMessage,
                one_line(text, 200),
                json!({ "text": cap(text), "handback": true }),
            )
        }
        // Agent-to-agent message (agent teams, or the main agent writing to a running subagent).
        "SendMessage" => {
            let to = s(&input, "to")
                .or_else(|| s(&input, "recipient"))
                .unwrap_or("");
            let text = s(&input, "summary")
                .filter(|t| !t.trim().is_empty())
                .or_else(|| s(&input, "message"))
                .or_else(|| s(&input, "content"))
                .unwrap_or("");
            let summary = match (to.is_empty(), text.trim().is_empty()) {
                (true, _) => "SendMessage".to_owned(),
                (false, true) => format!("Message to {}", one_line(to, 60)),
                (false, false) => {
                    format!("Message to {}: {}", one_line(to, 60), one_line(text, 160))
                }
            };
            mk(
                id,
                EventKind::ToolCall,
                summary,
                json!({ "tool": name, "input": input, "recipient": (!to.is_empty()).then_some(to) }),
            )
        }
        "Task" | "Agent" => {
            let desc = s(&input, "description").unwrap_or("");
            let kind = s(&input, "subagent_type").unwrap_or("agent");
            mk(
                id,
                EventKind::SubagentStart,
                format!("{kind}: {}", one_line(desc, 160)),
                // Tagged with the subagent it launches, so switching that subagent off also
                // hides its launch line.
                json!({ "tool": name, "input": input, "subagent": kind }),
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
        // A question (AskUserQuestion) arrives as PreToolUse and, when nothing answered it
        // there, again as PermissionRequest: both map to one event with the same id.
        "PreToolUse" | "PermissionRequest" if s(p, "tool_name") == Some(ASK_TOOL) => {
            let input = p.get("tool_input").cloned().unwrap_or(Value::Null);
            let raw = input.get("questions").cloned().unwrap_or(Value::Null);
            let questions = question::normalize(&raw, "question");
            let key = fleetperch_core::fnv64(raw.to_string().as_bytes());
            let summary = if questions.is_empty() {
                "Asking you a question".to_owned()
            } else {
                format!("Asks: {}", one_line(&question::digest(&questions), 190))
            };
            b.events.push(Event::new(
                format!("cc:ask:{sid}:{key:x}"),
                sid,
                ID,
                now,
                EventKind::PermissionRequest,
                summary,
                json!({ "tool": ASK_TOOL, "questions": questions, "blocking": true }),
            ));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Adapter;

    fn line(sid: &str, uuid: &str, text: &str) -> String {
        json!({
            "type": "assistant", "sessionId": sid, "uuid": uuid, "isSidechain": true,
            "timestamp": "2026-12-10T10:00:00Z", "cwd": "/w/p",
            "message": { "id": format!("m-{uuid}"), "model": "m", "content": [{ "type": "text", "text": text }] }
        })
        .to_string()
    }

    #[test]
    fn tags_subagent_events_from_meta_file() {
        let dir = std::env::temp_dir().join(format!("fp-cc-sub-{}", std::process::id()));
        let sub = dir.join("proj").join("s1").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("agent-abc.jsonl");
        std::fs::write(
            sub.join("agent-abc.meta.json"),
            r#"{"agentType":"Explore","description":"Find the parser","toolUseId":"toolu_9"}"#,
        )
        .unwrap();

        let a = ClaudeCode::default();
        let mut ctx = Value::Null;
        let b = a.parse_line(&file, &line("s1", "u1", "found it"), &mut ctx);
        assert!(!b.events.is_empty());
        assert!(b.events.iter().all(|e| e.payload["subagent"] == "Explore"));
        assert_eq!(ctx["subagent"], "Explore", "cached per file");
        let e = &b.events[0];
        assert_eq!(e.payload["subagent_run"], "abc");
        assert_eq!(e.payload["subagent_desc"], "Find the parser");
        assert_eq!(e.payload["subagent_launch"], "cc:tool:toolu_9");

        // The handback tool call is the subagent's report.
        let handback = json!({
            "type": "assistant", "sessionId": "s1", "uuid": "u3", "isSidechain": true,
            "timestamp": "2026-12-10T10:00:05Z",
            "message": { "id": "m3", "model": "m", "content": [{ "type": "tool_use", "id": "toolu_h", "name": "SubagentHandback", "input": { "message": "Parser is in src/parse.rs" } }] }
        });
        let b = a.parse_line(&file, &handback.to_string(), &mut ctx);
        let e = b
            .events
            .iter()
            .find(|e| e.kind == EventKind::AssistantMessage)
            .unwrap();
        assert_eq!(e.summary, "Parser is in src/parse.rs");

        // Main-session transcripts are not tagged.
        let main = dir.join("proj").join("s1.jsonl");
        let mut ctx2 = Value::Null;
        let b = a.parse_line(&main, &line("s1", "u2", "hi"), &mut ctx2);
        assert!(b.events.iter().all(|e| e.payload.get("subagent").is_none()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn available_tools_combines_snapshot_and_deferred_and_skips_sidechain() {
        let dir = std::env::temp_dir().join(format!("fp-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.jsonl");
        let lines = [
            r#"{"type":"attachment","attachment":{"type":"prompt_snapshot","tools":[{"name":"Read","schema":{}},{"name":"Bash","schema":{}}]}}"#,
            r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["mcp__docs__search","WebSearch"],"removedNames":[]}}"#,
            r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":[],"removedNames":["WebSearch"]}}"#,
            r#"{"type":"attachment","isSidechain":true,"attachment":{"type":"deferred_tools_delta","addedNames":["SideOnly"]}}"#,
            "not json",
        ];
        std::fs::write(&f, lines.join("\n")).unwrap();
        assert_eq!(
            available_tools(&f, true).unwrap(),
            ["Bash", "Read", "mcp__docs__search"]
        );
        assert!(available_tools(&f, false)
            .unwrap()
            .contains(&"SideOnly".to_owned()));
        std::fs::write(&f, "{}\n").unwrap();
        assert_eq!(available_tools(&f, true), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
